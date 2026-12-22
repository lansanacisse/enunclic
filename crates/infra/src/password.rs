//! Hachage des mots de passe en Argon2id, hors des fils d'exécution réseau.

use std::sync::Arc;

use argon2::{
    Argon2,
    password_hash::{PasswordHasher as _, PasswordVerifier as _, phc::PasswordHash},
};
use secrecy::{ExposeSecret, SecretString};
use tokio::sync::Semaphore;

use crate::{InfraError, Result};

#[derive(Clone)]
pub struct PasswordHasher {
    // Chaque calcul occupe environ 19 Mo : on borne le nombre de calculs simultanés.
    slots: Arc<Semaphore>,
    decoy: Arc<str>,
}

impl PasswordHasher {
    pub fn new(concurrency: usize) -> Result<Self> {
        Ok(Self {
            slots: Arc::new(Semaphore::new(concurrency.max(1))),
            decoy: hash_now("mot de passe factice")?.into(),
        })
    }

    pub async fn hash(&self, password: SecretString) -> Result<String> {
        self.run(move || hash_now(password.expose_secret())).await
    }

    /// Avec `None`, le calcul a lieu quand même : la durée ne révèle pas si le compte existe.
    pub async fn verify(&self, password: SecretString, hash: Option<String>) -> Result<bool> {
        let known = hash.is_some();
        let hash = hash.unwrap_or_else(|| self.decoy.to_string());
        self.run(move || {
            let parsed = PasswordHash::new(&hash)
                .map_err(|_| InfraError::Password("empreinte illisible"))?;
            Ok(Argon2::default()
                .verify_password(password.expose_secret().as_bytes(), &parsed)
                .is_ok())
        })
        .await
        .map(|valid| valid && known)
    }

    async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let permit = self
            .slots
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| InfraError::Interrupted)?;
        tokio::task::spawn_blocking(move || {
            let result = work();
            drop(permit);
            result
        })
        .await
        .map_err(|_| InfraError::Interrupted)?
    }
}

fn hash_now(password: &str) -> Result<String> {
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|hash| hash.to_string())
        .map_err(|_| InfraError::Password("hachage impossible"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_the_right_password_of_a_known_account_passes() {
        let hasher = PasswordHasher::new(1).unwrap();
        let hash = hasher.hash("quatre chevaux verts".into()).await.unwrap();
        assert!(hash.starts_with("$argon2id$"));
        assert!(
            hasher
                .verify("quatre chevaux verts".into(), Some(hash.clone()))
                .await
                .unwrap()
        );
        assert!(
            !hasher
                .verify("quatre chevaux bleus".into(), Some(hash))
                .await
                .unwrap()
        );
        assert!(
            !hasher
                .verify("mot de passe factice".into(), None)
                .await
                .unwrap()
        );
    }
}
