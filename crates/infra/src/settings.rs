//! Configuration par variables d'environnement, préfixe `ENUNCLIC_`.
//!
//! `ENUNCLIC_X_FILE=/chemin` lit la valeur de `ENUNCLIC_X` dans un fichier. C'est la forme sous
//! laquelle les gestionnaires de secrets montent les clés en production.

use std::{collections::HashMap, net::SocketAddr};

use config::{Config, ConfigError, Environment};
use secrecy::SecretString;
use serde::{Deserialize, de::DeserializeOwned};

const PREFIX: &str = "ENUNCLIC_";

#[derive(Debug, Deserialize)]
pub struct DatabaseSettings {
    pub database_url: SecretString,
    #[serde(default = "default_pool")]
    pub database_pool: u32,
}

#[derive(Debug, Deserialize)]
pub struct KeySettings {
    /// « id:base64,id:base64 ». La première clé chiffre les nouveaux comptes.
    pub master_keys: SecretString,
    pub email_hash_key: SecretString,
}

#[derive(Debug, Deserialize)]
pub struct ApiSettings {
    #[serde(default = "default_addr")]
    pub http_addr: SocketAddr,
    /// À activer seulement derrière un proxy qui complète X-Forwarded-For.
    #[serde(default)]
    pub trust_proxy: bool,
    pub jwt_secret: SecretString,
    pub smtp_url: SecretString,
    pub mail_from: String,
    #[serde(default = "default_auth_rate")]
    pub auth_requests_per_minute: u32,
    #[serde(default = "default_rate")]
    pub requests_per_minute: u32,
    /// Sites dont l'extension peut enregistrer une offre, séparés par des virgules.
    #[serde(default)]
    pub capture_sites: String,
    /// Domaine des adresses qui reçoivent les alertes.
    #[serde(default = "default_inbound_domain")]
    pub inbound_domain: String,
    /// Partagé avec le service qui reçoit les e-mails. Sans lui, la route de réception est fermée.
    pub inbound_secret: Option<SecretString>,
}

#[derive(Debug, Deserialize)]
pub struct WorkerSettings {
    pub redis_url: SecretString,
    #[serde(default = "default_import_minutes")]
    pub import_every_minutes: u32,
    #[serde(default = "default_selection_minutes")]
    pub selection_every_minutes: u32,
    /// Heure de Paris à partir de laquelle la sélection du jour est préparée.
    #[serde(default = "default_selection_hour")]
    pub selection_from_hour: u8,
}

/// Sans clé, les traitements IA sont désactivés.
#[derive(Debug, Deserialize)]
pub struct MistralSettings {
    pub mistral_api_key: Option<SecretString>,
    #[serde(default = "default_mistral_url")]
    pub mistral_api_url: String,
    /// Lecture de CV et score.
    #[serde(default = "default_fast_model")]
    pub mistral_fast_model: String,
    /// Rédaction des lettres.
    #[serde(default = "default_writing_model")]
    pub mistral_writing_model: String,
}

/// Connexion au compte ChatGPT de l'utilisateur. À n'activer que sur une installation locale, sauf
/// accord d'OpenAI.
#[derive(Debug, Clone, Deserialize)]
pub struct ChatGptSettings {
    #[serde(default)]
    pub chatgpt_enabled: bool,
    /// Adresse de retour, obligatoirement en 127.0.0.1.
    #[serde(default = "default_chatgpt_callback")]
    pub chatgpt_callback_url: String,
    #[serde(default = "default_chatgpt_auth")]
    pub chatgpt_auth_url: String,
    /// Même service vu du navigateur, s'il a une autre adresse. Sert aux essais.
    pub chatgpt_login_url: Option<String>,
    #[serde(default = "default_chatgpt_api")]
    pub chatgpt_api_url: String,
    /// Modèle proposé au départ. À défaut, le premier de la liste d'OpenAI.
    pub chatgpt_model: Option<String>,
}

/// Sans identifiants, l'import est désactivé.
#[derive(Debug, Deserialize)]
pub struct FranceTravailSettings {
    pub ft_client_id: Option<SecretString>,
    pub ft_client_secret: Option<SecretString>,
    #[serde(default = "default_ft_token_url")]
    pub ft_token_url: String,
    #[serde(default = "default_ft_api_url")]
    pub ft_api_url: String,
}

fn default_pool() -> u32 {
    10
}
fn default_addr() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 8080))
}
fn default_auth_rate() -> u32 {
    10
}
fn default_inbound_domain() -> String {
    "alertes.enunclic.localhost".to_owned()
}
fn default_import_minutes() -> u32 {
    360
}
fn default_ft_token_url() -> String {
    "https://entreprise.francetravail.fr/connexion/oauth2/access_token?realm=%2Fpartenaire"
        .to_owned()
}
fn default_ft_api_url() -> String {
    "https://api.francetravail.io/partenaire/offresdemploi".to_owned()
}
/// Point d'accès européen : l'adresse api.mistral.ai ne garantit pas la région de traitement.
fn default_mistral_url() -> String {
    "https://api.eu.mistral.ai".to_owned()
}
fn default_fast_model() -> String {
    "mistral-small-latest".to_owned()
}
fn default_writing_model() -> String {
    "mistral-medium-latest".to_owned()
}
fn default_chatgpt_callback() -> String {
    "http://127.0.0.1:8080/auth/chatgpt/callback".to_owned()
}
fn default_chatgpt_auth() -> String {
    "https://auth.openai.com".to_owned()
}
fn default_chatgpt_api() -> String {
    "https://api.openai.com/v1".to_owned()
}
fn default_selection_minutes() -> u32 {
    30
}
fn default_selection_hour() -> u8 {
    5
}
fn default_rate() -> u32 {
    120
}

pub fn load<T: DeserializeOwned>() -> Result<T, ConfigError> {
    from_vars(
        std::env::vars_os()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?))),
    )
}

fn from_vars<T: DeserializeOwned>(
    vars: impl Iterator<Item = (String, String)>,
) -> Result<T, ConfigError> {
    let mut values = HashMap::new();
    for (name, value) in vars.filter(|(name, _)| name.starts_with(PREFIX)) {
        if let Some(target) = name.strip_suffix("_FILE") {
            let content = std::fs::read_to_string(&value)
                .map_err(|_| ConfigError::Message(format!("{name} : fichier illisible")))?;
            values.insert(target.to_owned(), content.trim_end().to_owned());
        } else {
            values.entry(name).or_insert(value);
        }
    }
    Config::builder()
        .add_source(
            Environment::with_prefix("ENUNCLIC")
                .prefix_separator("_")
                .try_parsing(true)
                .source(Some(values)),
        )
        .build()?
        .try_deserialize()
}

#[cfg(test)]
mod tests {
    use super::*;
    use secrecy::ExposeSecret;

    fn vars(list: &[(&str, &str)]) -> impl Iterator<Item = (String, String)> {
        list.iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect::<Vec<_>>()
            .into_iter()
    }

    #[test]
    fn a_secret_file_wins_over_the_variable() {
        let path = std::env::temp_dir().join(format!("enunclic-{}", uuid::Uuid::now_v7()));
        std::fs::write(&path, "redis://fichier\n").unwrap();
        let settings: WorkerSettings = from_vars(vars(&[
            ("ENUNCLIC_REDIS_URL", "redis://variable"),
            ("ENUNCLIC_REDIS_URL_FILE", path.to_str().unwrap()),
        ]))
        .unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(settings.redis_url.expose_secret(), "redis://fichier");
    }

    #[test]
    fn a_missing_value_is_named_and_secrets_stay_hidden() {
        let error = from_vars::<DatabaseSettings>(vars(&[]))
            .unwrap_err()
            .to_string();
        assert!(error.contains("database_url"), "{error}");
        let settings: DatabaseSettings = from_vars(vars(&[(
            "ENUNCLIC_DATABASE_URL",
            "postgres://u:motdepasse@h/b",
        )]))
        .unwrap();
        assert!(!format!("{settings:?}").contains("motdepasse"));
        assert_eq!(settings.database_pool, 10);
    }
}
