//! Connexion au compte ChatGPT de l'utilisateur, par le protocole officiel « Sign in with ChatGPT ».
//!
//! L'utilisateur s'identifie sur la page d'OpenAI. Enunclic reçoit une autorisation, jamais le mot de
//! passe. OpenAI réserve cette connexion aux projets open source et aux installations locales : une
//! version hébergée ou payante doit d'abord obtenir son accord.
//! Référence : <https://developers.openai.com/siwc/token-sharing-open-source>

use std::{sync::Arc, time::Duration};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use enunclic_domain::consent::ConsentPurpose;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header, jwk::JwkSet};
use reqwest::{Client, StatusCode, Url};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;
use thiserror::Error;
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    Result,
    crypto::{Keyring, Slot, UserKey, random, sha256},
    llm::{Answer, LlmError, Prompt},
    settings::ChatGptSettings,
    store,
};

/// Identifiant commun de la première connexion. OpenAI en attribue ensuite un par compte.
const FIRST_CLIENT: &str = "dynamic_agent_client";
const SCOPES: &str =
    "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
const PLAN_SCOPE: &str = "chatgpt.tokens.use.direct";
const RESOURCE: &str = "https://api.openai.com/v1";
/// Un jeton est renouvelé un peu avant sa fin.
const MARGIN_SECONDS: i64 = 60;

/// Raison montrée à l'utilisateur sur la page de retour.
#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
pub enum ConnectError {
    #[error("tentative inconnue, déjà utilisée ou expirée")]
    Expired,
    #[error("accès refusé par l'utilisateur")]
    Denied,
    #[error("forfait ChatGPT non utilisable")]
    NoPlan,
    #[error("réponse d'OpenAI refusée : {0}")]
    Rejected(&'static str),
    #[error("OpenAI injoignable")]
    Network,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ChatGptModel {
    pub id: String,
    pub name: String,
}

/// Ce que l'utilisateur voit de sa connexion.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ChatGptStatus {
    pub email: Option<String>,
    /// La session a pris fin chez OpenAI, il faut se reconnecter.
    pub expired: bool,
    pub model: Option<String>,
    pub models: Vec<ChatGptModel>,
}

#[derive(Clone)]
pub struct ChatGpt(Arc<Inner>);

struct Inner {
    http: Client,
    settings: ChatGptSettings,
}

#[derive(Serialize, Deserialize)]
struct Attempt {
    nonce: String,
    verifier: String,
    /// Absent à la première connexion.
    client_id: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Account {
    client_id: String,
    subject: Option<String>,
    email: Option<String>,
    tokens: Option<Tokens>,
    models: Vec<ChatGptModel>,
    model: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Tokens {
    access: String,
    refresh: String,
    expires_at: i64,
}

#[derive(Deserialize)]
struct TokenReply {
    access_token: String,
    refresh_token: Option<String>,
    id_token: Option<String>,
    expires_in: i64,
    scope: Option<String>,
}

#[derive(Deserialize)]
struct Discovery {
    issuer: String,
    jwks_uri: String,
    revocation_endpoint: Option<String>,
}

#[derive(Deserialize)]
struct Identity {
    sub: String,
    nonce: Option<String>,
    email: Option<String>,
}

fn account_slot(user: Uuid) -> Slot {
    Slot {
        user,
        column: "chatgpt_accounts.content",
        row: user,
    }
}

fn attempt_slot(user: Uuid) -> Slot {
    Slot {
        user,
        column: "chatgpt_attempts.content",
        row: user,
    }
}

fn secret() -> Result<String> {
    Ok(URL_SAFE_NO_PAD.encode(random::<32>()?))
}

impl ChatGpt {
    /// `None` si la connexion n'est pas activée sur cette installation.
    pub fn new(settings: ChatGptSettings) -> std::result::Result<Option<Self>, LlmError> {
        if !settings.chatgpt_enabled {
            return Ok(None);
        }
        let http = Client::builder()
            .timeout(Duration::from_secs(120))
            .connect_timeout(Duration::from_secs(5))
            // Une redirection inattendue pourrait emporter un jeton.
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("Enunclic/0.1")
            .build()
            .map_err(|_| LlmError::Client)?;
        Ok(Some(Self(Arc::new(Inner { http, settings }))))
    }

    /// Adresse de la page de connexion d'OpenAI, à ouvrir dans le navigateur.
    pub async fn start(&self, pool: &PgPool, key: &UserKey, user: Uuid) -> Result<String> {
        let client_id = load(pool, key, user)
            .await?
            .map(|account| account.client_id);
        let (state, nonce, verifier) = (secret()?, secret()?, secret()?);
        let challenge = URL_SAFE_NO_PAD.encode(sha256(&[verifier.as_bytes()]));
        let host = sqlx::query_scalar!("SELECT id FROM installation")
            .fetch_one(pool)
            .await?;
        let settings = &self.0.settings;
        let login = settings
            .chatgpt_login_url
            .as_deref()
            .unwrap_or(&settings.chatgpt_auth_url);
        let mut url = Url::parse(&format!(
            "{}/api/accounts/authorize",
            login.trim_end_matches('/')
        ))
        .map_err(|_| LlmError::Client)?;
        {
            let mut query = url.query_pairs_mut();
            query
                .append_pair("client_id", client_id.as_deref().unwrap_or(FIRST_CLIENT))
                .append_pair("ext_agent_host_id", &format!("urn:uuid:{host}"))
                .append_pair("response_type", "code")
                .append_pair("redirect_uri", &settings.chatgpt_callback_url)
                .append_pair("scope", SCOPES)
                .append_pair("resource", RESOURCE)
                .append_pair("state", &state)
                .append_pair("nonce", &nonce)
                .append_pair("code_challenge_method", "S256")
                .append_pair("code_challenge", &challenge);
            if client_id.is_none() {
                query.append_pair("agent_name_hint", "Enunclic");
            }
        }
        let attempt = Attempt {
            nonce,
            verifier,
            client_id,
        };
        let mut tx = pool.begin().await?;
        sqlx::query!(
            "DELETE FROM chatgpt_attempts
             WHERE user_id = $1 OR created_at < now() - interval '10 minutes'",
            user
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            "INSERT INTO chatgpt_attempts (state_hash, user_id, content_enc) VALUES ($1, $2, $3)",
            &sha256(&[state.as_bytes()]),
            user,
            key.seal_json(attempt_slot(user), &attempt)?
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(url.into())
    }

    /// Termine la connexion au retour d'OpenAI. `state` relie ce retour au compte Enunclic.
    pub async fn finish(
        &self,
        pool: &PgPool,
        keyring: &Keyring,
        back: Callback,
    ) -> Result<std::result::Result<(), ConnectError>> {
        // Effacée avant tout le reste : une tentative ne sert qu'une fois.
        let row = sqlx::query!(
            "DELETE FROM chatgpt_attempts WHERE state_hash = $1
             AND created_at > now() - interval '10 minutes' RETURNING user_id, content_enc",
            &sha256(&[back.state.as_bytes()])
        )
        .fetch_optional(pool)
        .await?;
        let Some(row) = row else {
            return Ok(Err(ConnectError::Expired));
        };
        let user = row.user_id;
        let Some(key) = store::user_key(pool, keyring, user).await? else {
            return Ok(Err(ConnectError::Expired));
        };
        let attempt: Attempt = key.open_json(attempt_slot(user), &row.content_enc)?;
        if back.error.is_some() {
            return Ok(Err(ConnectError::Denied));
        }
        let Some(code) = back.code else {
            return Ok(Err(ConnectError::Rejected("code absent")));
        };
        let client_id = match (attempt.client_id, back.client_id) {
            (Some(known), Some(given)) if known != given => {
                return Ok(Err(ConnectError::Rejected("client différent")));
            }
            (Some(known), _) => known,
            (None, Some(given)) if given != FIRST_CLIENT => given,
            (None, _) => return Ok(Err(ConnectError::Rejected("client absent"))),
        };
        // Gardé avant l'échange : un nouvel essai ne crée pas un second enregistrement.
        let mut account = load(pool, &key, user).await?.unwrap_or_default();
        account.client_id.clone_from(&client_id);
        save(pool, &key, user, &account).await?;

        let reply = match self.exchange(&client_id, &code, &attempt.verifier).await {
            Ok(reply) => reply,
            Err(error) => return Ok(Err(error)),
        };
        let identity = match self.identify(&reply, &client_id, &attempt.nonce).await {
            Ok(identity) => identity,
            Err(error) => return Ok(Err(error)),
        };
        let granted = reply.scope.as_deref().unwrap_or_default();
        let refresh = reply.refresh_token.clone();
        let (true, Some(refresh)) = (granted.split(' ').any(|s| s == PLAN_SCOPE), refresh) else {
            return Ok(Err(ConnectError::NoPlan));
        };
        let models = match self.models(&reply.access_token).await {
            Ok(models) if !models.is_empty() => models,
            Ok(_) => return Ok(Err(ConnectError::NoPlan)),
            Err(error) => return Ok(Err(error)),
        };
        let kept = account
            .model
            .filter(|model| models.iter().any(|m| &m.id == model));
        let wanted = self.0.settings.chatgpt_model.clone();
        let model = kept
            .or_else(|| wanted.filter(|model| models.iter().any(|m| &m.id == model)))
            .or_else(|| models.first().map(|m| m.id.clone()));
        // Retiré pendant la connexion, l'accord l'emporte.
        if !store::consents::has(pool, user, ConsentPurpose::OpenaiProcessing).await? {
            self.revoke(&client_id, &refresh).await;
            return Ok(Err(ConnectError::Denied));
        }
        let account = Account {
            client_id,
            subject: Some(identity.sub),
            email: identity.email,
            tokens: Some(Tokens {
                expires_at: OffsetDateTime::now_utc().unix_timestamp() + reply.expires_in,
                access: reply.access_token,
                refresh,
            }),
            models,
            model,
        };
        save(pool, &key, user, &account).await?;
        tracing::info!("compte ChatGPT connecté");
        Ok(Ok(()))
    }

    pub async fn status(
        &self,
        pool: &PgPool,
        key: &UserKey,
        user: Uuid,
    ) -> Result<Option<ChatGptStatus>> {
        // Sans identité vérifiée, la connexion n'est jamais allée au bout.
        Ok(load(pool, key, user)
            .await?
            .filter(|account| account.subject.is_some())
            .map(|account| ChatGptStatus {
                email: account.email,
                expired: account.tokens.is_none(),
                model: account.model,
                models: account.models,
            }))
    }

    /// Renvoie `false` si ce modèle n'est pas proposé à ce compte.
    pub async fn choose(
        &self,
        pool: &PgPool,
        key: &UserKey,
        user: Uuid,
        model: &str,
    ) -> Result<bool> {
        let mut tx = pool.begin().await?;
        let Some(mut account) = load(&mut *tx, key, user).await? else {
            return Ok(false);
        };
        if !account.models.iter().any(|m| m.id == model) {
            return Ok(false);
        }
        account.model = Some(model.to_owned());
        save(&mut *tx, key, user, &account).await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Ferme la session chez OpenAI puis oublie tout. `false` si OpenAI n'a pas confirmé.
    pub async fn disconnect(&self, pool: &PgPool, key: &UserKey, user: Uuid) -> Result<bool> {
        let mut tx = pool.begin().await?;
        // Le verrou évite de fermer une session qu'une tâche est en train de renouveler.
        let account = load(&mut *tx, key, user).await?;
        sqlx::query!("DELETE FROM chatgpt_accounts WHERE user_id = $1", user)
            .execute(&mut *tx)
            .await?;
        sqlx::query!("DELETE FROM chatgpt_attempts WHERE user_id = $1", user)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(match account.and_then(|a| Some((a.client_id, a.tokens?))) {
            Some((client_id, tokens)) => self.revoke(&client_id, &tokens.refresh).await,
            None => true,
        })
    }

    /// Répond avec le forfait de l'utilisateur. `None` s'il n'a pas connecté son compte.
    pub(crate) async fn ask(
        &self,
        pool: &PgPool,
        key: &UserKey,
        user: Uuid,
        prompt: &Prompt,
    ) -> Result<Option<Answer>> {
        if !store::consents::has(pool, user, ConsentPurpose::OpenaiProcessing).await? {
            return Ok(None);
        }
        let Some((access, model)) = self.session(pool, key, user).await? else {
            return Ok(None);
        };
        let mut answer = self.respond(&access, &model, prompt, true).await;
        // Le format imposé n'est pas documenté pour ce mode : à défaut, on le décrit au modèle.
        if matches!(answer, Err(LlmError::Status(400))) {
            answer = self.respond(&access, &model, prompt, false).await;
        }
        if matches!(answer, Err(LlmError::ChatGptExpired)) {
            // Accès retiré depuis ChatGPT : l'utilisateur le verra dans ses réglages.
            let mut tx = pool.begin().await?;
            if let Some(mut account) = load(&mut *tx, key, user).await?
                && account.tokens.as_ref().is_some_and(|t| t.access == access)
            {
                account.tokens = None;
                save(&mut *tx, key, user, &account).await?;
            }
            tx.commit().await?;
        }
        Ok(Some(answer?))
    }

    /// Jeton valable et modèle choisi. Le renouvellement est réservé à une tâche à la fois.
    async fn session(
        &self,
        pool: &PgPool,
        key: &UserKey,
        user: Uuid,
    ) -> Result<Option<(String, String)>> {
        let mut tx = pool.begin().await?;
        let Some(mut account) = load(&mut *tx, key, user).await? else {
            return Ok(None);
        };
        if account.subject.is_none() {
            return Ok(None);
        }
        let (Some(tokens), Some(model)) = (account.tokens.clone(), account.model.clone()) else {
            return Err(LlmError::ChatGptExpired.into());
        };
        let now = OffsetDateTime::now_utc().unix_timestamp();
        if tokens.expires_at - MARGIN_SECONDS > now {
            return Ok(Some((tokens.access, model)));
        }
        let reply = self
            .token(&[
                ("grant_type", "refresh_token"),
                ("client_id", &account.client_id),
                ("refresh_token", &tokens.refresh),
                ("resource", RESOURCE),
            ])
            .await;
        let renewed = match reply {
            Ok(reply) => Some(Tokens {
                expires_at: now + reply.expires_in,
                access: reply.access_token,
                // Chaque renouvellement remplace aussi le jeton de renouvellement.
                refresh: reply.refresh_token.unwrap_or(tokens.refresh),
            }),
            Err(ConnectError::Network) => return Err(LlmError::Network.into()),
            Err(_) => None,
        };
        account.tokens.clone_from(&renewed);
        save(&mut *tx, key, user, &account).await?;
        tx.commit().await?;
        match renewed {
            Some(tokens) => Ok(Some((tokens.access, model))),
            None => Err(LlmError::ChatGptExpired.into()),
        }
    }

    async fn respond(
        &self,
        access: &str,
        model: &str,
        prompt: &Prompt,
        strict: bool,
    ) -> std::result::Result<Answer, LlmError> {
        let mut body = json!({
            "model": model,
            "instructions": prompt.system,
            "input": [{ "role": "user", "content": prompt.input.to_string() }],
            // Imposés par OpenAI dans ce mode. Rien n'est conservé pour l'historique.
            "store": false,
            "stream": true,
        });
        if strict {
            body["text"] = json!({ "format": {
                "type": "json_schema", "name": prompt.task, "strict": true, "schema": prompt.schema,
            }});
        } else {
            body["instructions"] = json!(format!(
                "{}\n\nRéponds uniquement par un objet JSON conforme à ce schéma, sans autre texte : {}",
                prompt.system, prompt.schema
            ));
        }
        let response = self
            .0
            .http
            .post(format!("{}/responses", self.api()))
            .bearer_auth(access)
            .json(&body)
            .send()
            .await
            .map_err(|_| LlmError::Network)?;
        let status = response.status();
        let text = response.text().await.map_err(|_| LlmError::Network)?;
        match status {
            StatusCode::OK => read_stream(&text, model),
            StatusCode::UNAUTHORIZED => Err(LlmError::ChatGptExpired),
            _ if text.contains("subscription_sharing_usage") => Err(LlmError::ChatGptLimit),
            status => Err(LlmError::Status(status.as_u16())),
        }
    }

    async fn models(&self, access: &str) -> std::result::Result<Vec<ChatGptModel>, ConnectError> {
        #[derive(Deserialize)]
        struct List {
            models: Vec<Model>,
        }
        #[derive(Deserialize)]
        struct Model {
            slug: String,
            display_name: Option<String>,
            visibility: Option<String>,
        }
        let response = self
            .0
            .http
            .get(format!("{}/models", self.api()))
            .timeout(Duration::from_secs(8))
            .bearer_auth(access)
            .send()
            .await
            .map_err(|_| ConnectError::Network)?;
        if response.status() == StatusCode::FORBIDDEN {
            return Err(ConnectError::NoPlan);
        }
        let list: List = response
            .json()
            .await
            .map_err(|_| ConnectError::Rejected("modèles"))?;
        Ok(list
            .models
            .into_iter()
            .filter(|model| model.visibility.as_deref() == Some("list"))
            .map(|model| ChatGptModel {
                name: model.display_name.unwrap_or_else(|| model.slug.clone()),
                id: model.slug,
            })
            .collect())
    }

    async fn exchange(
        &self,
        client_id: &str,
        code: &str,
        verifier: &str,
    ) -> std::result::Result<TokenReply, ConnectError> {
        self.token(&[
            ("grant_type", "authorization_code"),
            ("client_id", client_id),
            ("code", code),
            ("code_verifier", verifier),
            ("redirect_uri", &self.0.settings.chatgpt_callback_url),
            ("resource", RESOURCE),
        ])
        .await
    }

    async fn token(&self, form: &[(&str, &str)]) -> std::result::Result<TokenReply, ConnectError> {
        let response = self
            .0
            .http
            .post(format!("{}/api/accounts/oauth/token", self.auth()))
            .timeout(Duration::from_secs(8))
            .form(form)
            .send()
            .await
            .map_err(|_| ConnectError::Network)?;
        match response.status() {
            StatusCode::OK => response
                .json()
                .await
                .map_err(|_| ConnectError::Rejected("jetons")),
            status if status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS => {
                Err(ConnectError::Network)
            }
            _ => Err(ConnectError::Rejected("autorisation")),
        }
    }

    /// Vérifie que la réponse vient bien d'OpenAI, pour cette application et cette tentative.
    async fn identify(
        &self,
        reply: &TokenReply,
        client_id: &str,
        nonce: &str,
    ) -> std::result::Result<Identity, ConnectError> {
        let bad = ConnectError::Rejected("identité");
        let token = reply.id_token.as_deref().ok_or(bad)?;
        let discovery = self.discovery().await?;
        let keys: JwkSet = self
            .0
            .http
            .get(&discovery.jwks_uri)
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .map_err(|_| ConnectError::Network)?
            .json()
            .await
            .map_err(|_| bad)?;
        let header = decode_header(token).map_err(|_| bad)?;
        // Seulement des signatures à clé publique : un secret partagé serait contrefaisable.
        let allowed = [
            Algorithm::RS256,
            Algorithm::PS256,
            Algorithm::ES256,
            Algorithm::EdDSA,
        ];
        if !allowed.contains(&header.alg) {
            return Err(bad);
        }
        let jwk = header
            .kid
            .as_deref()
            .and_then(|kid| keys.find(kid))
            .ok_or(bad)?;
        let mut rules = Validation::new(header.alg);
        rules.set_audience(&[client_id]);
        rules.set_issuer(&[&discovery.issuer]);
        rules.set_required_spec_claims(&["exp", "aud", "iss", "sub"]);
        let identity =
            decode::<Identity>(token, &DecodingKey::from_jwk(jwk).map_err(|_| bad)?, &rules)
                .map_err(|_| bad)?
                .claims;
        if identity.nonce.as_deref() != Some(nonce) {
            return Err(bad);
        }
        Ok(identity)
    }

    async fn discovery(&self) -> std::result::Result<Discovery, ConnectError> {
        self.0
            .http
            .get(format!("{}/.well-known/openid-configuration", self.auth()))
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .map_err(|_| ConnectError::Network)?
            .json()
            .await
            .map_err(|_| ConnectError::Rejected("configuration"))
    }

    async fn revoke(&self, client_id: &str, refresh: &str) -> bool {
        let Ok(Discovery {
            revocation_endpoint: Some(url),
            ..
        }) = self.discovery().await
        else {
            return false;
        };
        self.0
            .http
            .post(url)
            .timeout(Duration::from_secs(5))
            .form(&[
                ("token", refresh),
                ("token_type_hint", "refresh_token"),
                ("client_id", client_id),
            ])
            .send()
            .await
            .is_ok_and(|response| response.status().is_success())
    }

    fn auth(&self) -> &str {
        self.0.settings.chatgpt_auth_url.trim_end_matches('/')
    }

    fn api(&self) -> &str {
        self.0.settings.chatgpt_api_url.trim_end_matches('/')
    }
}

/// Paramètres du retour d'OpenAI. Rien n'y est fiable avant vérification.
#[derive(Deserialize)]
pub struct Callback {
    #[serde(default)]
    pub state: String,
    pub code: Option<String>,
    pub client_id: Option<String>,
    pub error: Option<String>,
}

pub(crate) async fn account_email(
    pool: &PgPool,
    key: &UserKey,
    user: Uuid,
) -> Result<Option<String>> {
    Ok(load(pool, key, user)
        .await?
        .and_then(|account| account.email))
}

async fn load<'e, E>(db: E, key: &UserKey, user: Uuid) -> Result<Option<Account>>
where
    E: sqlx::PgExecutor<'e>,
{
    sqlx::query_scalar!(
        "SELECT content_enc FROM chatgpt_accounts WHERE user_id = $1 FOR UPDATE",
        user
    )
    .fetch_optional(db)
    .await?
    .map(|sealed| Ok(key.open_json(account_slot(user), &sealed)?))
    .transpose()
}

async fn save<'e, E>(db: E, key: &UserKey, user: Uuid, account: &Account) -> Result<()>
where
    E: sqlx::PgExecutor<'e>,
{
    sqlx::query!(
        "INSERT INTO chatgpt_accounts (user_id, content_enc) VALUES ($1, $2)
         ON CONFLICT (user_id) DO UPDATE SET content_enc = $2, updated_at = now()",
        user,
        key.seal_json(account_slot(user), account)?
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Lit une réponse envoyée morceau par morceau. Elle ne compte que si OpenAI la déclare terminée.
fn read_stream(stream: &str, model: &str) -> std::result::Result<Answer, LlmError> {
    let mut text = String::new();
    for line in stream.lines() {
        let Some(event) = line
            .strip_prefix("data:")
            .and_then(|data| serde_json::from_str::<Value>(data).ok())
        else {
            continue;
        };
        match event["type"].as_str() {
            Some("response.output_text.delta") => {
                text.push_str(event["delta"].as_str().unwrap_or_default());
            }
            Some("response.completed") => {
                let usage = &event["response"]["usage"];
                let count = |name: &str| {
                    usage[name]
                        .as_i64()
                        .and_then(|n| i32::try_from(n).ok())
                        .unwrap_or(0)
                };
                return Ok(Answer {
                    text,
                    model: format!("{CHATGPT_PREFIX}{model}"),
                    input_tokens: count("input_tokens"),
                    output_tokens: count("output_tokens"),
                });
            }
            Some("response.failed" | "error") => {
                let limited = event.to_string().contains("subscription_sharing_usage");
                return Err(if limited {
                    LlmError::ChatGptLimit
                } else {
                    LlmError::Status(502)
                });
            }
            Some("response.incomplete") => return Err(LlmError::Format),
            _ => {}
        }
    }
    // Coupée en route.
    Err(LlmError::Network)
}

/// Marque la consommation prise sur le forfait de l'utilisateur, hors du quota d'Enunclic.
pub(crate) const CHATGPT_PREFIX: &str = "chatgpt/";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_completed_stream_counts() {
        let delta = r#"data: {"type":"response.output_text.delta","delta":"[1"}

data: {"type":"response.output_text.delta","delta":"]"}
"#;
        let done = r#"data: {"type":"response.completed","response":{"usage":{"input_tokens":5,"output_tokens":2}}}"#;
        let answer = read_stream(&format!("event: x\n{delta}\n{done}\n"), "gpt").unwrap();
        assert_eq!((answer.text.as_str(), answer.input_tokens), ("[1]", 5));
        assert_eq!(answer.model, "chatgpt/gpt");
        assert_eq!(read_stream(delta, "gpt").err(), Some(LlmError::Network));
        let limit = r#"data: {"type":"response.failed","response":{"error":{"code":"subscription_sharing_usage_limit_exceeded"}}}"#;
        assert_eq!(
            read_stream(limit, "gpt").err(),
            Some(LlmError::ChatGptLimit)
        );
    }
}
