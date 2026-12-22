//! Appels à un modèle de langage, au format « chat completions » de Mistral.
//!
//! Le modèle n'a accès à aucun outil. Il reçoit des données et doit répondre dans un format fixe :
//! une consigne cachée dans une offre ou un CV ne peut donc rien déclencher.

use std::{sync::Arc, time::Duration};

use reqwest::{Client, StatusCode};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sqlx::PgPool;
use thiserror::Error;
use uuid::Uuid;

use crate::{Result, settings::MistralSettings};

/// Jetons par compte et par jour, pour qu'une erreur ne coûte jamais cher.
const DAILY_TOKENS: i64 = 400_000;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum LlmError {
    #[error("client HTTPS impossible à créer, certificats racine absents ?")]
    Client,
    #[error("clé refusée")]
    Credentials,
    #[error("réponse {0}")]
    Status(u16),
    #[error("service injoignable")]
    Network,
    #[error("réponse incomplète ou illisible")]
    Format,
    #[error("quota quotidien du compte atteint")]
    Quota,
    #[error("modèle non configuré")]
    Disabled,
}

impl LlmError {
    /// Vrai si réessayer plus tard donnerait le même résultat, ou coûterait pour rien.
    #[must_use]
    pub fn is_permanent(&self) -> bool {
        match self {
            Self::Format | Self::Quota | Self::Disabled => true,
            Self::Status(status) => (400..500).contains(status) && *status != 429,
            Self::Client | Self::Credentials | Self::Network => false,
        }
    }

    /// Code montré à l'utilisateur.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Quota => "daily_quota",
            Self::Disabled => "ai_disabled",
            _ => "ai_failed",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Quality {
    /// Lecture de CV et score.
    Fast,
    /// Rédaction en français.
    Writing,
}

pub struct Prompt {
    /// Nom de la tâche, repris dans le suivi de consommation.
    pub task: &'static str,
    pub quality: Quality,
    pub system: &'static str,
    /// Données à traiter, déjà débarrassées de ce qui désigne le candidat.
    pub input: Value,
    pub schema: Value,
}

#[derive(Clone)]
pub struct Llm(Option<Arc<Inner>>);

struct Inner {
    http: Client,
    key: SecretString,
    url: String,
    fast: String,
    writing: String,
}

#[derive(Deserialize)]
struct Reply {
    model: String,
    choices: Vec<Choice>,
    #[serde(default)]
    usage: Usage,
}

#[derive(Deserialize)]
struct Choice {
    message: Message,
    finish_reason: String,
}

#[derive(Deserialize)]
struct Message {
    content: Option<Value>,
}

#[derive(Default, Deserialize)]
struct Usage {
    #[serde(default)]
    prompt_tokens: i32,
    #[serde(default)]
    completion_tokens: i32,
}

impl Llm {
    /// Sans clé, chaque appel répond `Disabled`.
    pub fn new(settings: MistralSettings) -> std::result::Result<Self, LlmError> {
        let Some(key) = settings.mistral_api_key else {
            return Ok(Self(None));
        };
        let http = Client::builder()
            .timeout(Duration::from_secs(90))
            .user_agent("Enunclic/0.1")
            .build()
            .map_err(|_| LlmError::Client)?;
        Ok(Self(Some(Arc::new(Inner {
            http,
            key,
            url: format!(
                "{}/v1/chat/completions",
                settings.mistral_api_url.trim_end_matches('/')
            ),
            fast: settings.mistral_fast_model,
            writing: settings.mistral_writing_model,
        }))))
    }

    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.0.is_some()
    }

    /// Renvoie la réponse et le nom du modèle. Une réponse mal formée est redemandée une fois.
    pub async fn ask<T: DeserializeOwned>(
        &self,
        pool: &PgPool,
        user: Uuid,
        prompt: &Prompt,
    ) -> Result<(T, String)> {
        let inner = self.0.as_ref().ok_or(LlmError::Disabled)?;
        let mut last = LlmError::Format;
        for _ in 0..2 {
            let used = sqlx::query_scalar!(
                r#"SELECT COALESCE(sum(input_tokens + output_tokens), 0) AS "used!" FROM llm_usage
                   WHERE user_id = $1 AND created_at > now() - interval '1 day'"#,
                user
            )
            .fetch_one(pool)
            .await?;
            if used >= DAILY_TOKENS {
                return Err(LlmError::Quota.into());
            }
            let reply = inner.call(prompt).await?;
            sqlx::query!(
                "INSERT INTO llm_usage (user_id, task, model, input_tokens, output_tokens)
                 SELECT id, $2, $3, $4, $5 FROM users WHERE id = $1",
                user,
                prompt.task,
                reply.model,
                reply.usage.prompt_tokens,
                reply.usage.completion_tokens
            )
            .execute(pool)
            .await?;
            match reply.read() {
                Ok(value) => return Ok((value, reply.model)),
                Err(error) => last = error,
            }
        }
        Err(last.into())
    }
}

impl Reply {
    fn read<T: DeserializeOwned>(&self) -> std::result::Result<T, LlmError> {
        let choice = self.choices.first().ok_or(LlmError::Format)?;
        if choice.finish_reason != "stop" {
            return Err(LlmError::Format);
        }
        let text = match &choice.message.content {
            Some(Value::String(text)) => text.clone(),
            // Certains modèles renvoient une liste de morceaux, dont leur raisonnement.
            Some(Value::Array(chunks)) => chunks
                .iter()
                .filter(|chunk| chunk["type"] == "text")
                .filter_map(|chunk| chunk["text"].as_str())
                .collect(),
            _ => return Err(LlmError::Format),
        };
        serde_json::from_str(&text).map_err(|_| LlmError::Format)
    }
}

impl Inner {
    async fn call(&self, prompt: &Prompt) -> std::result::Result<Reply, LlmError> {
        let (model, temperature) = match prompt.quality {
            Quality::Fast => (&self.fast, 0.0),
            Quality::Writing => (&self.writing, 0.4),
        };
        let response = self
            .http
            .post(&self.url)
            .bearer_auth(self.key.expose_secret())
            .json(&json!({
                "model": model,
                "temperature": temperature,
                "max_tokens": 4000,
                "messages": [
                    { "role": "system", "content": prompt.system },
                    { "role": "user", "content": prompt.input.to_string() },
                ],
                "response_format": {
                    "type": "json_schema",
                    "json_schema": { "name": prompt.task, "strict": true, "schema": prompt.schema },
                },
            }))
            .send()
            .await
            .map_err(|_| LlmError::Network)?;
        match response.status() {
            StatusCode::OK => response.json().await.map_err(|_| LlmError::Format),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(LlmError::Credentials),
            status => Err(LlmError::Status(status.as_u16())),
        }
    }
}

/// Objet JSON strict : tous les champs sont obligatoires, aucun autre n'est accepté.
pub(crate) fn object(properties: Value) -> Value {
    let required: Vec<String> = properties
        .as_object()
        .map(|map| map.keys().cloned().collect())
        .unwrap_or_default();
    json!({ "type": "object", "properties": properties, "required": required, "additionalProperties": false })
}

pub(crate) fn array(items: Value) -> Value {
    json!({ "type": "array", "items": items })
}

pub(crate) fn text() -> Value {
    json!({ "type": "string" })
}

pub(crate) fn optional_text() -> Value {
    json!({ "type": ["string", "null"] })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(content: &Value, finish: &str) -> std::result::Result<Vec<u8>, LlmError> {
        serde_json::from_value::<Reply>(json!({ "model": "m", "choices":
            [{ "message": { "content": content }, "finish_reason": finish }] }))
        .unwrap()
        .read()
    }

    #[test]
    fn only_complete_json_is_accepted() {
        assert_eq!(reply(&json!("[1]"), "stop"), Ok(vec![1]));
        let chunks =
            json!([{ "type": "thinking", "thinking": [] }, { "type": "text", "text": "[2]" }]);
        assert_eq!(reply(&chunks, "stop"), Ok(vec![2]));
        assert_eq!(reply(&json!("[1]"), "length"), Err(LlmError::Format));
        assert_eq!(reply(&json!("Voici : [1]"), "stop"), Err(LlmError::Format));
        assert_eq!(reply(&Value::Null, "stop"), Err(LlmError::Format));
    }

    #[test]
    fn only_temporary_errors_are_retried_later() {
        assert!(!LlmError::Status(429).is_permanent());
        assert!(!LlmError::Status(503).is_permanent());
        assert!(LlmError::Status(422).is_permanent());
    }
}
