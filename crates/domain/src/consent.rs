//! Accords donnés par l'utilisateur, un par finalité.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConsentPurpose {
    /// Envoi du profil, sans les coordonnées, à un modèle de langage.
    AiProcessing,
    /// Même envoi, mais à OpenAI, avec le compte ChatGPT de l'utilisateur.
    OpenaiProcessing,
    /// Enregistrement d'une offre lue ou collée, sur clic.
    OfferCapture,
    /// Lecture des alertes transférées par l'utilisateur.
    EmailAlerts,
}

impl ConsentPurpose {
    pub const ALL: [Self; 4] = [
        Self::AiProcessing,
        Self::OpenaiProcessing,
        Self::OfferCapture,
        Self::EmailAlerts,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AiProcessing => "ai_processing",
            Self::OpenaiProcessing => "openai_processing",
            Self::OfferCapture => "offer_capture",
            Self::EmailAlerts => "email_alerts",
        }
    }

    /// À changer dès que le texte présenté change : l'accord devra être redemandé.
    #[must_use]
    pub fn current_text_version(self) -> &'static str {
        "2026-12-22b"
    }
}

/// Un accord ne vaut que pour le texte réellement présenté.
#[must_use]
pub fn is_active(purpose: ConsentPurpose, granted: bool, text_version: &str) -> bool {
    granted && text_version == purpose.current_text_version()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_old_text_no_longer_counts() {
        let purpose = ConsentPurpose::AiProcessing;
        assert!(is_active(purpose, true, purpose.current_text_version()));
        assert!(!is_active(purpose, true, "2020-01-01"));
        assert!(!is_active(purpose, false, purpose.current_text_version()));
    }
}
