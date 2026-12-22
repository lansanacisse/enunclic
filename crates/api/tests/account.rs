//! Parcours complets, avec un vrai serveur HTTP et une vraie base PostgreSQL.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{net::SocketAddr, time::Duration};

use enunclic_infra::{
    MIGRATOR,
    chatgpt::ChatGpt,
    crypto::Keyring,
    export,
    mail::{Mail, Mailer},
    settings::{ApiSettings, ChatGptSettings},
    store::account::purge_expired,
};
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;

const EMAIL: &str = "camille@exemple.fr";
const INBOUND_SECRET: &str = "secret partage avec le service de reception";
const PASSWORD: &str = "quatre chevaux verts";

struct Server {
    base: String,
    client: Client,
    mailer: Mailer,
    pool: PgPool,
}

fn keyring() -> Keyring {
    let key = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=";
    Keyring::new(&format!("test:{key}").into(), &key.to_owned().into()).unwrap()
}

impl Server {
    async fn start(pool: PgPool) -> Self {
        Self::with_limit(pool, 1000).await
    }

    async fn with_limit(pool: PgPool, limit: u32) -> Self {
        Self::build(pool, limit, None).await
    }

    async fn build(pool: PgPool, auth_requests_per_minute: u32, chatgpt: Option<ChatGpt>) -> Self {
        let mailer = Mailer::capture();
        let settings = ApiSettings {
            http_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
            trust_proxy: false,
            jwt_secret: "secret de test assez long pour HS256".to_owned().into(),
            smtp_url: String::new().into(),
            mail_from: String::new(),
            auth_requests_per_minute,
            requests_per_minute: 1000,
            capture_sites: "apec".to_owned(),
            inbound_domain: "alertes.exemple.fr".to_owned(),
            inbound_secret: Some(INBOUND_SECRET.to_owned().into()),
        };
        let app = enunclic_api::build(pool.clone(), keyring(), mailer.clone(), chatgpt, &settings)
            .unwrap();
        let listener = tokio::net::TcpListener::bind(settings.http_addr)
            .await
            .unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            .unwrap();
        });
        Self {
            base,
            client: Client::new(),
            mailer,
            pool,
        }
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let mut request = self
            .client
            .request(method, format!("{}/v1{path}", self.base));
        if !token.is_empty() {
            request = request.bearer_auth(token);
        }
        if !body.is_null() {
            request = request.json(&body);
        }
        let response = request.send().await.unwrap();
        let status = response.status();
        (status, response.json().await.unwrap_or(Value::Null))
    }

    async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(Method::POST, path, "", body).await
    }

    async fn get(&self, path: &str, token: &str) -> (StatusCode, Value) {
        self.call(Method::GET, path, token, Value::Null).await
    }

    /// Attend l'e-mail numéro `index`, envoyé en tâche de fond.
    async fn mail(&self, index: usize) -> (String, Mail) {
        for _ in 0..200 {
            if let Some(mail) = self.mailer.captured().get(index) {
                return mail.clone();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("e-mail {index} jamais envoyé");
    }

    async fn code(&self, index: usize) -> String {
        match self.mail(index).await.1 {
            Mail::VerifyEmail { code } | Mail::ResetPassword { code } => code,
            Mail::AlreadyRegistered => panic!("aucun code dans cet e-mail"),
        }
    }

    async fn sign_up(&self, email: &str) -> Value {
        let index = self.mailer.captured().len();
        let account = json!({ "email": email, "password": PASSWORD });
        assert_eq!(self.post("/auth/register", account.clone()).await.0, 202);
        let code = self.code(index).await;
        let verify = json!({ "email": email, "password": PASSWORD, "code": code });
        assert_eq!(self.post("/auth/verify-email", verify).await.0, 204);
        let (status, session) = self.post("/auth/login", account).await;
        assert_eq!(status, 200);
        session
    }
}

fn token(session: &Value) -> &str {
    session["access_token"].as_str().unwrap()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_unverified_account_cannot_log_in(pool: PgPool) {
    let server = Server::start(pool).await;
    let account = json!({ "email": EMAIL, "password": PASSWORD });
    server.post("/auth/register", account.clone()).await;
    let (status, body) = server.post("/auth/login", account).await;
    assert_eq!(
        (status.as_u16(), body["code"].as_str()),
        (401, Some("email_not_verified"))
    );

    let wrong = json!({ "email": EMAIL, "password": PASSWORD, "code": "AAAAAAAAAA" });
    assert_eq!(
        server.post("/auth/verify-email", wrong).await.1["code"],
        "wrong_code"
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn existing_accounts_are_not_revealed(pool: PgPool) {
    let server = Server::start(pool).await;
    server.sign_up(EMAIL).await;

    let again = json!({ "email": "Camille@Exemple.fr", "password": "un autre mot de passe" });
    assert_eq!(
        server.post("/auth/register", again).await,
        (StatusCode::ACCEPTED, Value::Null)
    );
    assert!(matches!(server.mail(1).await.1, Mail::AlreadyRegistered));

    let known = server
        .post(
            "/auth/login",
            json!({ "email": EMAIL, "password": "faux mot de passe" }),
        )
        .await;
    let unknown = server
        .post(
            "/auth/login",
            json!({ "email": "x@exemple.fr", "password": "faux mot de passe" }),
        )
        .await;
    assert_eq!(known, unknown);
    assert_eq!(known.0, 401);

    for email in [EMAIL, "x@exemple.fr"] {
        assert_eq!(
            server
                .post("/auth/password/forgot", json!({ "email": email }))
                .await
                .0,
            202
        );
    }
}

/// Un tiers s'inscrit avec l'adresse de la victime juste avant qu'elle ne saisisse son code.
#[sqlx::test(migrator = "MIGRATOR")]
async fn a_squatter_cannot_choose_the_password(pool: PgPool) {
    let server = Server::start(pool).await;
    server
        .post(
            "/auth/register",
            json!({ "email": EMAIL, "password": PASSWORD }),
        )
        .await;
    server.code(0).await;
    server
        .post(
            "/auth/register",
            json!({ "email": EMAIL, "password": "mot de passe du tiers" }),
        )
        .await;
    let code = server.code(1).await;
    let verify = json!({ "email": EMAIL, "password": PASSWORD, "code": code });
    assert_eq!(server.post("/auth/verify-email", verify).await.0, 401);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn reusing_an_old_refresh_token_closes_the_session(pool: PgPool) {
    let server = Server::start(pool).await;
    let session = server.sign_up(EMAIL).await;
    let refresh = |t: &Value| json!({ "refresh_token": t["refresh_token"] });

    let (status, second) = server.post("/auth/refresh", refresh(&session)).await;
    assert_eq!(status, 200);
    // Réponse perdue par le navigateur : l'ancien jeton reste toléré quelques secondes.
    assert_eq!(server.post("/auth/refresh", refresh(&session)).await.0, 200);

    sqlx::query("UPDATE refresh_tokens SET used_at = used_at - interval '1 minute'")
        .execute(&server.pool)
        .await
        .unwrap();
    assert_eq!(server.post("/auth/refresh", refresh(&session)).await.0, 401);
    assert_eq!(server.post("/auth/refresh", refresh(&second)).await.0, 401);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn logout_and_password_reset_close_sessions(pool: PgPool) {
    let server = Server::start(pool).await;
    let session = server.sign_up(EMAIL).await;
    let refresh = json!({ "refresh_token": session["refresh_token"] });
    assert_eq!(server.post("/auth/logout", refresh.clone()).await.0, 204);
    assert_eq!(server.post("/auth/refresh", refresh).await.0, 401);

    let login = json!({ "email": EMAIL, "password": PASSWORD });
    let other = server.post("/auth/login", login.clone()).await.1;
    server
        .post("/auth/password/forgot", json!({ "email": EMAIL }))
        .await;
    let code = server.code(1).await;
    let reset = json!({ "email": EMAIL, "code": code.to_lowercase(), "new_password": "cinq chevaux bleus" });
    assert_eq!(
        server.post("/auth/password/reset", reset.clone()).await.0,
        204
    );
    assert_eq!(server.post("/auth/password/reset", reset).await.0, 400);
    assert_eq!(
        server
            .post(
                "/auth/refresh",
                json!({ "refresh_token": other["refresh_token"] })
            )
            .await
            .0,
        401
    );
    assert_eq!(server.post("/auth/login", login).await.0, 401);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn profile_facts_and_criteria(pool: PgPool) {
    let server = Server::start(pool).await;
    let session = server.sign_up(EMAIL).await;
    let t = token(&session);

    let identity = json!({ "first_name": "Camille", "phone": "06 00 00 00 00" });
    assert_eq!(
        server.call(Method::PATCH, "/profile", t, identity).await.0,
        200
    );
    let (_, profile) = server
        .call(Method::PATCH, "/profile", t, json!({ "phone": null }))
        .await;
    assert_eq!(profile["identity"]["first_name"], "Camille");
    assert_eq!(profile["identity"]["phone"], Value::Null);
    let (status, body) = server
        .call(Method::PATCH, "/profile", t, json!({ "phone": "abc" }))
        .await;
    assert_eq!(
        (status.as_u16(), body["errors"][0]["field"].as_str()),
        (422, Some("phone"))
    );

    let job = json!({ "content": { "kind": "experience", "title": "Contrôleuse de gestion",
        "company": "Exemple SA", "start": "2020-03" } });
    let (status, experience) = server.call(Method::POST, "/profile/facts", t, job).await;
    assert_eq!(status, 201);
    let result = |parent: &Value| {
        json!({ "parent_id": parent,
        "content": { "kind": "achievement", "text": "Clôture réduite de 3 jours" } })
    };
    assert_eq!(
        server
            .call(Method::POST, "/profile/facts", t, result(&Value::Null))
            .await
            .0,
        422
    );
    let (status, achievement) = server
        .call(Method::POST, "/profile/facts", t, result(&experience["id"]))
        .await;
    assert_eq!(status, 201);

    let path = format!("/profile/facts/{}", experience["id"].as_str().unwrap());
    let changed_kind = json!({ "content": { "kind": "skill", "name": "Excel" } });
    assert_eq!(
        server.call(Method::PATCH, &path, t, changed_kind).await.0,
        409
    );
    assert_eq!(
        server.call(Method::DELETE, &path, t, Value::Null).await.0,
        204
    );
    let (_, profile) = server.get("/profile", t).await;
    assert_eq!(
        profile["facts"],
        json!([]),
        "le résultat {achievement} doit suivre l'expérience"
    );
    assert_eq!(profile["version"], 6);

    let criteria = json!({
        "job_titles": ["Contrôleur de gestion"], "contract_types": ["cdi"],
        "remote_modes": ["hybride", "total"], "excluded_sectors": ["64"],
        "locations": [{ "insee_code": "69123", "label": "Lyon", "lat": 45.76, "lon": 4.84, "radius_km": 30 }],
        "paused": false,
        "private": { "min_salary_eur": 58000, "expected_salary_eur": 65000,
            "current_employer": "Exemple SA", "excluded_companies": ["Autre SA"] }
    });
    let (status, saved) = server
        .call(Method::PUT, "/criteria", t, criteria.clone())
        .await;
    assert_eq!((status.as_u16(), &saved["criteria"]), (200, &criteria));
    assert_eq!(server.get("/criteria", t).await.1["version"], 2);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_repeated_creation_makes_one_fact(pool: PgPool) {
    let server = Server::start(pool).await;
    let session = server.sign_up(EMAIL).await;
    let mut ids = vec![];
    for _ in 0..2 {
        let response = server
            .client
            .post(format!("{}/v1/profile/facts", server.base))
            .bearer_auth(token(&session))
            .header("idempotency-key", "clic-0001")
            .json(&json!({ "content": { "kind": "skill", "name": "Excel" } }))
            .send()
            .await
            .unwrap();
        ids.push(response.json::<Value>().await.unwrap()["id"].clone());
    }
    assert_eq!(ids[0], ids[1]);
    assert_eq!(
        server.get("/profile", token(&session)).await.1["facts"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn accounts_are_isolated(pool: PgPool) {
    let server = Server::start(pool).await;
    let camille = server.sign_up(EMAIL).await;
    let sacha = server.sign_up("sacha@exemple.fr").await;
    let skill = json!({ "content": { "kind": "skill", "name": "Excel" } });
    let (_, fact) = server
        .call(
            Method::POST,
            "/profile/facts",
            token(&camille),
            skill.clone(),
        )
        .await;
    let path = format!("/profile/facts/{}", fact["id"].as_str().unwrap());
    assert_eq!(
        server
            .call(Method::PATCH, &path, token(&sacha), skill)
            .await
            .0,
        404
    );
    assert_eq!(
        server
            .call(Method::DELETE, &path, token(&sacha), Value::Null)
            .await
            .0,
        404
    );

    let (_, export) = server
        .call(
            Method::POST,
            "/account/export",
            token(&camille),
            Value::Null,
        )
        .await;
    let path = format!("/account/export/{}", export["id"].as_str().unwrap());
    assert_eq!(server.get(&path, token(&sacha)).await.0, 404);
    assert_eq!(server.get(&path, "").await.0, 401);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn consent_requires_the_current_text(pool: PgPool) {
    let server = Server::start(pool).await;
    let session = server.sign_up(EMAIL).await;
    let t = token(&session);
    let decide = |granted: bool, version: &str| json!({ "purpose": "ai_processing", "granted": granted, "text_version": version });
    let (_, list) = server.get("/consents", t).await;
    assert!(
        list.as_array()
            .unwrap()
            .iter()
            .all(|c| c["active"] == false),
        "aucun accord par défaut"
    );
    let version = list[0]["current_text_version"].as_str().unwrap().to_owned();
    assert_eq!(
        server
            .call(Method::PUT, "/consents", t, decide(true, "2020-01-01"))
            .await
            .0,
        409
    );
    assert_eq!(
        server
            .call(Method::PUT, "/consents", t, decide(true, &version))
            .await
            .1[0]["active"],
        true
    );
    assert_eq!(
        server
            .call(Method::PUT, "/consents", t, decide(false, "2020-01-01"))
            .await
            .1[0]["active"],
        false
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn export_then_delete_everything(pool: PgPool) {
    let server = Server::start(pool).await;
    let session = server.sign_up(EMAIL).await;
    let t = token(&session);
    server
        .call(
            Method::PATCH,
            "/profile",
            t,
            json!({ "first_name": "Camille" }),
        )
        .await;
    server
        .call(
            Method::POST,
            "/profile/facts",
            t,
            json!({ "content": { "kind": "skill", "name": "Excel" } }),
        )
        .await;

    let (status, export) = server
        .call(Method::POST, "/account/export", t, Value::Null)
        .await;
    assert_eq!(status, 202);
    assert_eq!(
        server
            .call(Method::POST, "/account/export", t, Value::Null)
            .await
            .1,
        export
    );
    let id = export["id"].as_str().unwrap();
    // Rejoué, comme si Redis avait livré la tâche deux fois.
    export::build(&server.pool, &keyring(), id.parse().unwrap())
        .await
        .unwrap();
    export::build(&server.pool, &keyring(), id.parse().unwrap())
        .await
        .unwrap();
    let (_, done) = server.get(&format!("/account/export/{id}"), t).await;
    assert_eq!(done["status"], "done");
    assert_eq!(done["archive"]["account"]["email"], EMAIL);
    assert_eq!(done["archive"]["identity"]["first_name"], "Camille");
    assert_eq!(done["archive"]["facts"][0]["content"]["name"], "Excel");

    let wrong = json!({ "password": "pas le bon du tout" });
    assert_eq!(
        server.call(Method::DELETE, "/account", t, wrong).await.0,
        403
    );
    assert_eq!(
        server
            .call(
                Method::DELETE,
                "/account",
                t,
                json!({ "password": PASSWORD })
            )
            .await
            .0,
        204
    );
    assert_eq!(
        server.get("/profile", t).await.0,
        401,
        "le jeton cesse aussitôt de fonctionner"
    );

    // Aucune table liée au compte ne garde de ligne, y compris celles des étapes suivantes.
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables
         WHERE table_schema = 'public' AND table_type = 'BASE TABLE'
           AND table_name NOT IN ('_sqlx_migrations', 'account_deletions', 'installation')",
    )
    .fetch_all(&server.pool)
    .await
    .unwrap();
    assert_eq!(tables.len(), 27);
    for table in tables {
        let rows: i64 =
            sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
                .fetch_one(&server.pool)
                .await
                .unwrap();
        assert_eq!(rows, 0, "{table}");
    }
}

/// Cherche les données personnelles dans une copie brute de toutes les lignes.
#[sqlx::test(migrator = "MIGRATOR")]
async fn nothing_personal_is_readable_in_the_database(pool: PgPool) {
    let server = Server::start(pool).await;
    let session = server.sign_up(EMAIL).await;
    let t = token(&session);
    server
        .call(
            Method::PATCH,
            "/profile",
            t,
            json!({ "last_name": "Introuvable" }),
        )
        .await;
    let job = json!({ "content": { "kind": "experience", "title": "Introuvable", "company": "Introuvable",
        "start": "2020-03" } });
    server.call(Method::POST, "/profile/facts", t, job).await;
    let criteria = json!({ "job_titles": [], "contract_types": ["cdi"], "remote_modes": ["total"],
        "private": { "current_employer": "Introuvable", "min_salary_eur": 61234 } });
    assert_eq!(
        server.call(Method::PUT, "/criteria", t, criteria).await.0,
        200
    );

    let dump: String = sqlx::query_scalar(
        "SELECT concat(
           (SELECT string_agg(encode(email_enc, 'escape') || u::text, '') FROM users u),
           (SELECT string_agg(encode(identity_enc, 'escape'), '') FROM candidate_profiles),
           (SELECT string_agg(encode(content_enc, 'escape'), '') FROM profile_facts),
           (SELECT string_agg(encode(private_enc, 'escape') || c::text, '') FROM search_criteria c))",
    )
    .fetch_one(&server.pool)
    .await
    .unwrap();
    assert!(dump.len() > 300);
    for secret in [
        "Introuvable",
        "camille",
        "61234",
        session["refresh_token"].as_str().unwrap(),
    ] {
        assert!(!dump.contains(secret), "{secret} est lisible en base");
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn repeated_attempts_are_blocked(pool: PgPool) {
    let server = Server::start(pool.clone()).await;
    let attempt = json!({ "email": EMAIL, "password": "faux mot de passe" });
    let mut last = StatusCode::OK;
    for _ in 0..11 {
        last = server.post("/auth/login", attempt.clone()).await.0;
    }
    assert_eq!(last, 429, "limite par adresse e-mail");

    let server = Server::with_limit(pool, 3).await;
    let refresh = json!({ "refresh_token": "inconnu" });
    for _ in 0..3 {
        assert_eq!(server.post("/auth/refresh", refresh.clone()).await.0, 401);
    }
    let (status, body) = server.post("/auth/refresh", refresh).await;
    assert_eq!(
        (status.as_u16(), body["code"].as_str()),
        (429, Some("too_many_requests"))
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn bad_requests_are_explained_without_echo(pool: PgPool) {
    let server = Server::start(pool).await;
    let url = format!("{}/v1/auth/login", server.base);
    let send = |body: String| {
        server
            .client
            .post(&url)
            .header("content-type", "application/json")
            .body(body)
            .send()
    };
    for (body, code) in [
        ("{".to_owned(), "invalid_json"),
        (
            r#"{"email":"secret@exemple.fr","password":1}"#.to_owned(),
            "invalid_body",
        ),
        (
            r#"{"email":"a@b.fr","password":"x","secret":1}"#.to_owned(),
            "invalid_body",
        ),
        ("x".repeat(70_000), "invalid_json"),
    ] {
        let response = send(body).await.unwrap();
        assert_eq!(response.headers()["x-content-type-options"], "nosniff");
        assert_eq!(response.headers()["cache-control"], "no-store");
        let text = response.text().await.unwrap();
        assert!(!text.contains("secret"), "{text}");
        assert!(
            text.contains(code) || text.contains("length limit"),
            "{text}"
        );
    }
    let (status, body) = server.get("/nulle-part", "").await;
    assert_eq!(
        (status.as_u16(), body["code"].as_str()),
        (404, Some("not_found"))
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn unconfirmed_accounts_expire(pool: PgPool) {
    let server = Server::start(pool).await;
    server.sign_up(EMAIL).await;
    server
        .post(
            "/auth/register",
            json!({ "email": "x@exemple.fr", "password": PASSWORD }),
        )
        .await;
    assert_eq!(purge_expired(&server.pool).await.unwrap().accounts, 0);
    sqlx::query("UPDATE users SET created_at = now() - interval '8 days'")
        .execute(&server.pool)
        .await
        .unwrap();
    assert_eq!(purge_expired(&server.pool).await.unwrap().accounts, 1);
}

impl Server {
    async fn consent(&self, token: &str, purpose: &str) {
        let (_, list) = self.get("/consents", token).await;
        let version = &list[0]["current_text_version"];
        let decision = json!({ "purpose": purpose, "granted": true, "text_version": version });
        assert_eq!(
            self.call(Method::PUT, "/consents", token, decision).await.0,
            200
        );
    }

    async fn receive(&self, secret: &str, to: &str, mail: &str) -> StatusCode {
        self.client
            .post(format!("{}/hooks/inbound-email", self.base))
            .bearer_auth(secret)
            .header("x-enunclic-recipient", to)
            .body(mail.to_owned())
            .send()
            .await
            .unwrap()
            .status()
    }

    /// Offres privées et résultats du matching, lus dans l'export du compte.
    async fn archive(&self, token: &str, user: uuid::Uuid) -> Value {
        enunclic_infra::matching::run(&self.pool, &keyring(), user)
            .await
            .unwrap();
        let (_, export) = self
            .call(Method::POST, "/account/export", token, Value::Null)
            .await;
        let id = export["id"].as_str().unwrap();
        export::build(&self.pool, &keyring(), id.parse().unwrap())
            .await
            .unwrap();
        self.get(&format!("/account/export/{id}"), token).await.1["archive"].clone()
    }

    async fn user_id(&self) -> uuid::Uuid {
        sqlx::query_scalar("SELECT id FROM users LIMIT 1")
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

const APEC: &str = "https://www.apec.fr/candidat/recherche-emploi.html/emploi/detail-offre/1W";

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_displayed_offer_is_saved_only_with_consent(pool: PgPool) {
    let server = Server::start(pool).await;
    let session = server.sign_up(EMAIL).await;
    let t = token(&session);
    let offer = |url: &str| {
        json!({ "url": url, "title": "Contrôleur de gestion F/H", "company": "Exemple SA",
            "location": "Lyon (69)", "contract_type": "cdi", "salary": "58 - 66 k€ brut annuel",
            "description": "Deux jours de télétravail." })
    };
    let send = |url: &str| server.call(Method::POST, "/offers/capture", t, offer(url));
    assert_eq!(send(APEC).await.1["code"], "consent_required");
    server.consent(t, "offer_capture").await;

    let (status, first) = send(&format!("{APEC}?utm_source=x")).await;
    assert_eq!(status, 201);
    assert_eq!(
        send(APEC).await.1,
        first,
        "la même page ne crée pas de doublon"
    );
    assert_eq!(
        send("https://www.hellowork.com/fr-fr/emplois/1.html")
            .await
            .1["code"],
        "site_not_allowed"
    );
    assert_eq!(send("http://exemple.fr/offre/1").await.0, 422);
    let closed = "https://www.linkedin.com/jobs/view/1";
    assert_eq!(send(closed).await.1["code"], "site_not_allowed");
    // Le site d'une entreprise est accepté, comme une annonce que l'utilisateur colle lui-même.
    assert_eq!(send("https://exemple.fr/offre/1").await.0, 201);
    let mut pasted = offer(closed);
    pasted["pasted"] = json!(true);
    let sent = server
        .call(Method::POST, "/offers/capture", t, pasted)
        .await;
    assert_eq!(sent.0, 201);

    let archive = server.archive(t, server.user_id().await).await;
    assert_eq!(archive["private_offers"][0]["url"], APEC);
    assert_eq!(archive["matches"][0]["rejected_by"], Value::Null);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn forwarded_alerts_become_private_offers(pool: PgPool) {
    let server = Server::start(pool).await;
    let session = server.sign_up(EMAIL).await;
    let t = token(&session);
    assert_eq!(
        server
            .call(Method::POST, "/inbound-alias", t, Value::Null)
            .await
            .0,
        403
    );
    server.consent(t, "email_alerts").await;
    let (status, alias) = server
        .call(Method::POST, "/inbound-alias", t, Value::Null)
        .await;
    assert_eq!(status, 201);
    let to = alias["address"].as_str().unwrap();
    assert!(to.ends_with("@alertes.exemple.fr") && !to.contains("camille"));

    let mail = format!(
        "From: a@exemple.fr\r\nMessage-ID: <1@x>\r\nContent-Type: text/html\r\n\r\n\
        <a href=\"{APEC}?u=1\">Controleur de gestion</a>"
    );
    assert_eq!(server.receive("mauvais secret", to, &mail).await, 401);
    assert_eq!(
        server
            .receive(INBOUND_SECRET, "inconnu@alertes.exemple.fr", &mail)
            .await,
        204
    );
    for _ in 0..2 {
        assert_eq!(
            server
                .receive(INBOUND_SECRET, &to.to_uppercase(), &mail)
                .await,
            204
        );
    }
    let gmail = "From: forwarding-noreply@google.com\r\nSubject: (#123456789) Gmail\r\n\r\nx";
    assert_eq!(server.receive(INBOUND_SECRET, to, gmail).await, 204);
    assert_eq!(
        server.get("/inbound-alias", t).await.1["forwarding_code"],
        "123456789"
    );

    let archive = server.archive(t, server.user_id().await).await;
    assert_eq!(archive["alert_address"], to);
    assert_eq!(archive["private_offers"].as_array().unwrap().len(), 1);
    assert_eq!(archive["matches"][0]["to_check"], json!(["contract"]));

    // Accord retiré : les messages suivants sont ignorés.
    let refuse = json!({ "purpose": "email_alerts", "granted": false, "text_version": "x" });
    server.call(Method::PUT, "/consents", t, refuse).await;
    let other = mail.replace("1@x", "2@x").replace("/1W", "/2W");
    assert_eq!(server.receive(INBOUND_SECRET, to, &other).await, 204);
    let offers: i64 = sqlx::query_scalar("SELECT count(*) FROM offers")
        .fetch_one(&server.pool)
        .await
        .unwrap();
    assert_eq!(offers, 1);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_cv_upload_is_checked(pool: PgPool) {
    let server = Server::start(pool).await;
    let session = server.sign_up(EMAIL).await;
    let t = token(&session);
    let upload = async |body: Vec<u8>| {
        let request = server.client.post(format!("{}/v1/profile/cv", server.base));
        let request = request
            .bearer_auth(t)
            .header("content-type", "application/pdf");
        request
            .body(body)
            .send()
            .await
            .map(|response| response.status().as_u16())
    };
    let pdf = |size: usize| [b"%PDF-1.4".to_vec(), vec![b' '; size]].concat();
    assert_eq!(upload(pdf(10)).await.unwrap(), 403, "accord nécessaire");
    server.consent(t, "ai_processing").await;
    assert_eq!(upload(b"PK bureautique".to_vec()).await.unwrap(), 400);
    assert_eq!(upload(pdf(1_000_000)).await.unwrap(), 202);
    // Le serveur peut couper la connexion avant la fin d'un envoi trop gros.
    assert!(
        upload(pdf(6_000_000))
            .await
            .map_or(true, |status| status == 413)
    );

    let (_, today) = server.get("/selections/today", t).await;
    assert_eq!(today["status"], "pending");
    let date = today["date"]
        .as_str()
        .expect("une date AAAA-MM-JJ, comme l'annonce OpenAPI");
    assert_eq!((date.len(), date.as_bytes()[4]), (10, b'-'));
    assert_eq!(today["missing"], json!(["confirmed_facts", "job_titles"]));
    let unknown = json!({ "offer_id": uuid::Uuid::now_v7() });
    let (status, body) = server
        .call(Method::POST, "/applications", t, unknown.clone())
        .await;
    assert_eq!(
        (status.as_u16(), body["code"].as_str()),
        (409, Some("no_confirmed_fact"))
    );
    let skill = json!({ "content": { "kind": "skill", "name": "Excel" } });
    server.call(Method::POST, "/profile/facts", t, skill).await;
    assert_eq!(
        server
            .call(Method::POST, "/applications", t, unknown)
            .await
            .0,
        404
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn answers_are_remembered_then_forgotten(pool: PgPool) {
    let server = Server::start(pool).await;
    let session = server.sign_up(EMAIL).await;
    let t = token(&session);
    let save = |question: &str, answer: &str| {
        let body = json!({ "question": question, "answer": answer });
        server.call(Method::POST, "/profile/answers", t, body)
    };
    assert_eq!(save("Préavis", "Un mois").await.0, 204);
    assert_eq!(save("Votre préavis ?", "Trois mois").await.0, 204);
    assert_eq!(save("Date de naissance", "1990").await.0, 422);
    let (_, list) = server.get("/profile/answers", t).await;
    assert_eq!(list.as_array().unwrap().len(), 1, "la dernière remplace");
    assert_eq!(list[0]["answer"], "Trois mois");

    let archive = server.archive(t, server.user_id().await).await;
    assert_eq!(archive["saved_answers"][0]["answer"], "Trois mois");
    let path = format!("/profile/answers/{}", list[0]["id"].as_str().unwrap());
    let remove = || server.call(Method::DELETE, &path, t, Value::Null);
    assert_eq!(remove().await.0, 204);
    assert_eq!(remove().await.0, 404);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn chatgpt_is_connected_only_after_consent(pool: PgPool) {
    // Désactivé par défaut : une version hébergée a besoin de l'accord d'OpenAI.
    let closed = Server::start(pool.clone()).await;
    let session = closed.sign_up(EMAIL).await;
    let t = token(&session);
    let connect = "/ai/chatgpt/connect";
    let (_, ai) = closed.get("/ai", t).await;
    assert_eq!(ai, json!({ "chatgpt_available": false, "chatgpt": null }));
    let refused = closed.call(Method::POST, connect, t, Value::Null).await;
    assert_eq!(refused.0, 404);

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let openai = format!("http://{}", listener.local_addr().unwrap());
    let fake = fake_mistral::openai::router();
    tokio::spawn(async move { axum::serve(listener, fake).await.unwrap() });
    let chatgpt = ChatGpt::new(ChatGptSettings {
        chatgpt_enabled: true,
        chatgpt_callback_url: "http://127.0.0.1:1/auth/chatgpt/callback".into(),
        chatgpt_auth_url: openai.clone(),
        chatgpt_login_url: None,
        chatgpt_api_url: format!("{openai}/v1"),
        chatgpt_model: None,
    })
    .unwrap();
    let server = Server::build(pool, 1000, chatgpt).await;
    let refused = server.call(Method::POST, connect, t, Value::Null).await;
    assert_eq!(refused.1["code"], "consent_required");
    let (_, consents) = server.get("/consents", t).await;
    let decide = |granted: bool| {
        let body = json!({ "purpose": "openai_processing", "granted": granted,
            "text_version": consents[1]["current_text_version"] });
        server.call(Method::PUT, "/consents", t, body)
    };
    assert_eq!(decide(true).await.0, 200);

    let (_, link) = server.call(Method::POST, connect, t, Value::Null).await;
    let page = server.client.get(link["url"].as_str().unwrap()).send();
    let html = page.await.unwrap().text().await.unwrap();
    // Le retour prévu, mais sur le port de ce serveur d'essai.
    let back = html.split('"').find(|part| part.contains("?code="));
    let back = back.unwrap().replace("http://127.0.0.1:1", &server.base);
    let answer = server.client.get(&back).send().await.unwrap();
    assert_eq!(answer.status(), 200);
    assert!(answer.text().await.unwrap().contains("est connecté"));
    let again = server.client.get(&back).send().await.unwrap();
    assert_eq!(again.status(), 400);

    let (_, ai) = server.get("/ai", t).await;
    assert_eq!(ai["chatgpt"]["model"], "gpt-fictif");
    let archive = server.archive(t, server.user_id().await).await;
    assert_eq!(archive["chatgpt_account"], "camille.chatgpt@exemple.fr");

    // Retirer l'accord déconnecte.
    assert_eq!(decide(false).await.0, 200);
    let (_, ai) = server.get("/ai", t).await;
    assert_eq!(ai["chatgpt"], Value::Null);
}
