//! Suivi d'une candidature.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ApplicationStatus {
    Preparing,
    ToReview,
    Approved,
    /// L'utilisateur a confirmé avoir cliqué lui-même sur le bouton d'envoi.
    Sent,
    Interview,
    OfferReceived,
    Declined,
    Withdrawn,
    /// La préparation a échoué, elle peut être redemandée.
    Failed,
}

impl ApplicationStatus {
    const ALL: [Self; 9] = [
        Self::Preparing,
        Self::ToReview,
        Self::Approved,
        Self::Sent,
        Self::Interview,
        Self::OfferReceived,
        Self::Declined,
        Self::Withdrawn,
        Self::Failed,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Preparing => "preparing",
            Self::ToReview => "to_review",
            Self::Approved => "approved",
            Self::Sent => "sent",
            Self::Interview => "interview",
            Self::OfferReceived => "offer_received",
            Self::Declined => "declined",
            Self::Withdrawn => "withdrawn",
            Self::Failed => "failed",
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.as_str() == raw)
    }

    /// Changements que l'utilisateur peut déclarer lui-même dans le suivi.
    /// « Approuvée » et « envoyée » ont leurs propres actions.
    #[must_use]
    pub fn can_become(self, next: Self) -> bool {
        match next {
            Self::Interview => self == Self::Sent,
            Self::OfferReceived => matches!(self, Self::Sent | Self::Interview),
            Self::Declined => matches!(self, Self::Sent | Self::Interview | Self::OfferReceived),
            Self::Withdrawn => !matches!(self, Self::Withdrawn | Self::Declined | Self::Preparing),
            _ => false,
        }
    }

    /// La lettre peut encore changer.
    #[must_use]
    pub fn is_editable(self) -> bool {
        matches!(self, Self::ToReview | Self::Approved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_leads_to_sent_without_its_own_action() {
        for status in ApplicationStatus::ALL {
            assert!(!status.can_become(ApplicationStatus::Sent));
            assert!(!status.can_become(ApplicationStatus::Approved));
            assert_eq!(ApplicationStatus::parse(status.as_str()), Some(status));
        }
    }

    #[test]
    fn an_answer_needs_a_sent_application() {
        assert!(ApplicationStatus::Sent.can_become(ApplicationStatus::Interview));
        assert!(!ApplicationStatus::Approved.can_become(ApplicationStatus::Interview));
        assert!(!ApplicationStatus::Withdrawn.can_become(ApplicationStatus::Withdrawn));
    }
}
