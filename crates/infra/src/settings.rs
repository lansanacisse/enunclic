//! Configuration par variables d'environnement, préfixe `JOBLESS_`.
//!
//! `JOBLESS_X_FILE=/chemin` lit la valeur de `JOBLESS_X` dans un fichier. C'est la forme sous
//! laquelle les gestionnaires de secrets montent les clés en production.

use std::{collections::HashMap, net::SocketAddr};

use config::{Config, ConfigError, Environment};
use secrecy::SecretString;
use serde::{Deserialize, de::DeserializeOwned};

const PREFIX: &str = "JOBLESS_";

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
}

#[derive(Debug, Deserialize)]
pub struct WorkerSettings {
    pub redis_url: SecretString,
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
            Environment::with_prefix("JOBLESS")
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
        let path = std::env::temp_dir().join(format!("jobless-{}", uuid::Uuid::now_v7()));
        std::fs::write(&path, "redis://fichier\n").unwrap();
        let settings: WorkerSettings = from_vars(vars(&[
            ("JOBLESS_REDIS_URL", "redis://variable"),
            ("JOBLESS_REDIS_URL_FILE", path.to_str().unwrap()),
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
            "JOBLESS_DATABASE_URL",
            "postgres://u:motdepasse@h/b",
        )]))
        .unwrap();
        assert!(!format!("{settings:?}").contains("motdepasse"));
        assert_eq!(settings.database_pool, 10);
    }
}
