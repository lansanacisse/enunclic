//! Connexion au compte ChatGPT, contre un faux OpenAI qui refuse tout écart avec la documentation.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::HashMap;

use enunclic_domain::{account::EmailAddress, consent::ConsentPurpose};
use enunclic_infra::{
    InfraError, MIGRATOR,
    chatgpt::{Callback, ChatGpt, ConnectError},
    crypto::{Keyring, UserKey},
    llm::{Llm, LlmError, Prompt, Quality},
    settings::{ChatGptSettings, MistralSettings},
    store,
};
use reqwest::Url;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

const EMAIL: &str = "camille@exemple.fr";

fn keyring() -> Keyring {
    let key = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=";
    Keyring::new(&format!("test:{key}").into(), &key.to_owned().into()).unwrap()
}

struct World {
    pool: PgPool,
    chatgpt: ChatGpt,
    llm: Llm,
    key: UserKey,
    user: Uuid,
}

impl World {
    async fn new(pool: PgPool) -> Self {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let fake = fake_mistral::router().merge(fake_mistral::openai::router());
        tokio::spawn(async move { axum::serve(listener, fake).await.unwrap() });
        let chatgpt = ChatGpt::new(ChatGptSettings {
            chatgpt_enabled: true,
            chatgpt_callback_url: "http://127.0.0.1:8080/auth/chatgpt/callback".into(),
            chatgpt_auth_url: base.clone(),
            chatgpt_login_url: None,
            chatgpt_api_url: format!("{base}/v1"),
            chatgpt_model: None,
        })
        .unwrap()
        .unwrap();
        let mistral = MistralSettings {
            mistral_api_key: Some("fictif".to_owned().into()),
            mistral_api_url: base,
            mistral_fast_model: "mistral-fictif".into(),
            mistral_writing_model: "mistral-fictif".into(),
        };
        let email = EmailAddress::parse(EMAIL).unwrap();
        store::account::register(&pool, &keyring(), &email, "hash", "CODE")
            .await
            .unwrap();
        let user = store::account::credentials(&pool, &keyring(), &email)
            .await
            .unwrap()
            .unwrap()
            .user;
        let key = store::user_key(&pool, &keyring(), user)
            .await
            .unwrap()
            .unwrap();
        let world = Self {
            llm: Llm::new(mistral, Some(chatgpt.clone())).unwrap(),
            chatgpt,
            pool,
            key,
            user,
        };
        world.consent(true).await;
        world
    }

    async fn consent(&self, granted: bool) {
        let purpose = ConsentPurpose::OpenaiProcessing;
        let text = purpose.current_text_version();
        store::consents::record(&self.pool, self.user, purpose, granted, text)
            .await
            .unwrap();
    }

    /// Ouvre la page de connexion et suit l'un de ses liens.
    async fn sign_in(&self, choice: &str) -> HashMap<String, String> {
        let url = self
            .chatgpt
            .start(&self.pool, &self.key, self.user)
            .await
            .unwrap();
        let page = reqwest::get(url).await.unwrap();
        assert_eq!(page.status(), 200);
        let html = page.text().await.unwrap();
        let start = html.find(&format!("id=\"{choice}\" href=\"")).unwrap();
        let link = html[start..].split('"').nth(3).unwrap();
        Url::parse(link)
            .unwrap()
            .query_pairs()
            .into_owned()
            .collect()
    }

    async fn come_back(&self, back: &HashMap<String, String>) -> Result<(), ConnectError> {
        let get = |name: &str| back.get(name).cloned();
        let callback = Callback {
            state: get("state").unwrap_or_default(),
            code: get("code"),
            client_id: get("client_id"),
            error: get("error"),
        };
        self.chatgpt
            .finish(&self.pool, &keyring(), callback)
            .await
            .unwrap()
    }

    async fn ask(&self, note: &str) -> Result<String, LlmError> {
        let prompt = Prompt {
            task: "answer_questions",
            quality: Quality::Writing,
            system: "Réponds.",
            input: json!({ "questions": [], "note": note }),
            schema: json!({ "type": "object" }),
        };
        match self
            .llm
            .ask::<Value>(&self.pool, &self.key, self.user, &prompt)
            .await
        {
            Ok((_, model)) => Ok(model),
            Err(InfraError::Llm(error)) => Err(error),
            Err(error) => panic!("{error}"),
        }
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_connected_account_answers_instead_of_mistral(pool: PgPool) {
    let world = World::new(pool).await;
    assert_eq!(world.ask("").await.as_deref(), Ok("mistral-fictif"));

    let back = world.sign_in("plus").await;
    assert_eq!(world.come_back(&back).await, Ok(()));
    let status = world
        .chatgpt
        .status(&world.pool, &world.key, world.user)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(status.email.as_deref(), Some("camille.chatgpt@exemple.fr"));
    assert_eq!(status.models.len(), 2, "un modèle caché n'est pas proposé");

    // Trois demandes de suite : le jeton est renouvelé à chaque fois.
    for _ in 0..3 {
        assert_eq!(world.ask("").await.as_deref(), Ok("chatgpt/gpt-fictif"));
    }
    let choose = async |model: &str| {
        let (pool, key) = (&world.pool, &world.key);
        world.chatgpt.choose(pool, key, world.user, model).await
    };
    assert!(!choose("interne").await.unwrap());
    assert!(choose("gpt-fictif-mini").await.unwrap());
    assert_eq!(
        world.ask("").await.as_deref(),
        Ok("chatgpt/gpt-fictif-mini")
    );

    // Une seconde connexion garde le client attribué par OpenAI et le modèle choisi.
    let again = world.sign_in("plus").await;
    assert_eq!(again["client_id"], back["client_id"]);
    assert_eq!(world.come_back(&again).await, Ok(()));
    assert_eq!(
        world.ask("").await.as_deref(),
        Ok("chatgpt/gpt-fictif-mini")
    );

    assert!(
        world
            .chatgpt
            .disconnect(&world.pool, &world.key, world.user)
            .await
            .unwrap()
    );
    assert_eq!(world.ask("").await.as_deref(), Ok("mistral-fictif"));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_doubtful_return_connects_nothing(pool: PgPool) {
    let world = World::new(pool).await;
    let back = world.sign_in("plus").await;
    let mut forged = back.clone();
    forged.insert("state".into(), "autre".into());
    assert_eq!(world.come_back(&forged).await, Err(ConnectError::Expired));
    assert_eq!(world.come_back(&back).await, Ok(()));
    assert_eq!(
        world.come_back(&back).await,
        Err(ConnectError::Expired),
        "un retour ne sert qu'une fois"
    );

    let mut other = world.sign_in("plus").await;
    other.insert("client_id".into(), "oaiapp_autre".into());
    assert!(matches!(
        world.come_back(&other).await,
        Err(ConnectError::Rejected(_))
    ));
    let refused = world.sign_in("refus").await;
    assert_eq!(world.come_back(&refused).await, Err(ConnectError::Denied));
    assert_eq!(world.ask("").await.as_deref(), Ok("chatgpt/gpt-fictif"));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_free_account_keeps_mistral(pool: PgPool) {
    let world = World::new(pool).await;
    let back = world.sign_in("gratuit").await;
    assert_eq!(world.come_back(&back).await, Err(ConnectError::NoPlan));
    let status = world
        .chatgpt
        .status(&world.pool, &world.key, world.user)
        .await
        .unwrap();
    assert!(status.is_none());
    assert_eq!(world.ask("").await.as_deref(), Ok("mistral-fictif"));
}

/// Changer de fournisseur en silence enverrait les données là où l'utilisateur ne les attend pas.
#[sqlx::test(migrator = "MIGRATOR")]
async fn mistral_never_replaces_chatgpt_silently(pool: PgPool) {
    let world = World::new(pool).await;
    let back = world.sign_in("plus").await;
    world.come_back(&back).await.unwrap();
    assert_eq!(
        world.ask("forfait épuisé").await,
        Err(LlmError::ChatGptLimit)
    );

    world.consent(false).await;
    assert_eq!(
        world.ask("").await.as_deref(),
        Ok("mistral-fictif"),
        "sans accord, rien ne part chez OpenAI"
    );
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn nothing_readable_is_stored(pool: PgPool) {
    let world = World::new(pool).await;
    let back = world.sign_in("plus").await;
    let row =
        sqlx::query_scalar::<_, String>("SELECT row_to_json(a)::text FROM chatgpt_attempts a")
            .fetch_one(&world.pool)
            .await
            .unwrap();
    assert!(!row.contains(&back["state"]));
    world.come_back(&back).await.unwrap();
    let row = sqlx::query_scalar::<_, Vec<u8>>("SELECT content_enc FROM chatgpt_accounts")
        .fetch_one(&world.pool)
        .await
        .unwrap();
    assert!(!String::from_utf8_lossy(&row).contains("exemple.fr"));
}
