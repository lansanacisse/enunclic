//! Rotation des jetons de rafraîchissement.

use time::{Duration, OffsetDateTime};

pub const REFRESH_LIFETIME: Duration = Duration::days(30);
/// Le navigateur peut arrêter le service worker entre l'envoi et la réponse.
/// Pendant ce délai, l'ancien jeton reste accepté au lieu d'être pris pour un vol.
pub const REUSE_GRACE: Duration = Duration::seconds(30);

#[derive(Debug, Clone, Copy)]
pub struct RefreshToken {
    pub expires_at: OffsetDateTime,
    pub used_at: Option<OffsetDateTime>,
    pub revoked_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshDecision {
    /// Émettre un nouveau jeton dans la même famille.
    Rotate,
    /// Refuser, sans autre conséquence.
    Refuse,
    /// Jeton déjà utilisé : probablement volé, toute la famille est fermée.
    RevokeFamily,
}

#[must_use]
pub fn decide_refresh(token: &RefreshToken, now: OffsetDateTime) -> RefreshDecision {
    if token.revoked_at.is_some() || token.expires_at <= now {
        return RefreshDecision::Refuse;
    }
    match token.used_at {
        None => RefreshDecision::Rotate,
        Some(used_at) if now - used_at <= REUSE_GRACE => RefreshDecision::Rotate,
        Some(_) => RefreshDecision::RevokeFamily,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: OffsetDateTime = OffsetDateTime::UNIX_EPOCH;

    fn token() -> RefreshToken {
        RefreshToken {
            expires_at: NOW + REFRESH_LIFETIME,
            used_at: None,
            revoked_at: None,
        }
    }

    #[test]
    fn a_fresh_token_rotates() {
        assert_eq!(decide_refresh(&token(), NOW), RefreshDecision::Rotate);
    }

    #[test]
    fn an_expired_or_revoked_token_is_refused() {
        let expired = RefreshToken {
            expires_at: NOW,
            ..token()
        };
        let revoked = RefreshToken {
            revoked_at: Some(NOW),
            ..token()
        };
        assert_eq!(decide_refresh(&expired, NOW), RefreshDecision::Refuse);
        assert_eq!(decide_refresh(&revoked, NOW), RefreshDecision::Refuse);
    }

    #[test]
    fn reuse_is_tolerated_only_during_the_grace_period() {
        let used = RefreshToken {
            used_at: Some(NOW),
            ..token()
        };
        assert_eq!(
            decide_refresh(&used, NOW + REUSE_GRACE),
            RefreshDecision::Rotate
        );
        assert_eq!(
            decide_refresh(&used, NOW + REUSE_GRACE + Duration::seconds(1)),
            RefreshDecision::RevokeFamily
        );
    }
}
