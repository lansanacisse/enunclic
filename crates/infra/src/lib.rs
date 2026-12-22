//! Accès à la base, chiffrement, e-mails et configuration.

pub mod alerts;
pub mod applications;
pub mod chatgpt;
pub mod codes;
pub mod crypto;
pub mod cv;
pub mod export;
pub mod france_travail;
pub mod import;
pub mod llm;
pub mod mail;
pub mod matching;
pub mod offer_url;
pub mod outbox;
pub mod password;
mod person;
pub mod selection;
pub mod settings;
pub mod store;
pub mod telemetry;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum InfraError {
    // Le message d'une erreur PostgreSQL ne contient pas les valeurs de la ligne.
    // Son champ DETAIL, lui, peut en contenir : ne jamais journaliser avec {:?}.
    #[error("base de données : {0}")]
    Database(#[from] sqlx::Error),
    #[error("migration : {0}")]
    Migration(#[from] sqlx::migrate::MigrateError),
    #[error("chiffrement : {0}")]
    Crypto(#[from] crypto::CryptoError),
    #[error("donnée illisible en base : {0}")]
    Corrupt(&'static str),
    #[error("mot de passe : {0}")]
    Password(&'static str),
    #[error("envoi d'e-mail : {0}")]
    Mail(&'static str),
    #[error("France Travail : {0}")]
    FranceTravail(#[from] france_travail::FranceTravailError),
    #[error("modèle de langage : {0}")]
    Llm(#[from] llm::LlmError),
    #[error("tâche interrompue")]
    Interrupted,
}

pub type Result<T> = std::result::Result<T, InfraError>;

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations");
