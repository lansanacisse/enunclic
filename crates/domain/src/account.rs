//! Adresse e-mail, mot de passe et codes à usage unique.

use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmailAddress(String);

#[derive(Debug, Error, PartialEq, Eq)]
#[error("adresse e-mail invalide")]
pub struct InvalidEmail;

impl EmailAddress {
    /// Normalise en minuscules, pour qu'une même personne n'ait pas deux comptes.
    pub fn parse(raw: &str) -> Result<Self, InvalidEmail> {
        let value = raw.trim().to_lowercase();
        let (local, domain) = value.split_once('@').ok_or(InvalidEmail)?;
        let domain_ok = domain.contains('.')
            && domain.split('.').all(|label| {
                !label.is_empty()
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            });
        let local_ok = !local.is_empty()
            && local.len() <= 64
            && !local.starts_with('.')
            && !local.ends_with('.')
            && !local.contains("..")
            && local
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+/=?^_`{|}~.-".contains(c));
        if domain_ok && local_ok && value.len() <= 254 {
            Ok(Self(value))
        } else {
            Err(InvalidEmail)
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn local_part(&self) -> &str {
        self.0.split('@').next().unwrap_or_default()
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum WeakPassword {
    #[error("le mot de passe doit contenir au moins 12 caractères")]
    TooShort,
    #[error("le mot de passe ne peut pas dépasser 128 caractères")]
    TooLong,
    #[error("le mot de passe ne doit pas contenir votre adresse e-mail")]
    ContainsEmail,
    #[error("le mot de passe est trop répétitif")]
    TooRepetitive,
}

pub fn check_password(password: &str, email: &EmailAddress) -> Result<(), WeakPassword> {
    let length = password.chars().count();
    if length < 12 {
        return Err(WeakPassword::TooShort);
    }
    if length > 128 {
        return Err(WeakPassword::TooLong);
    }
    let local = email.local_part();
    if local.len() >= 4 && password.to_lowercase().contains(local) {
        return Err(WeakPassword::ContainsEmail);
    }
    let distinct: std::collections::HashSet<char> = password.chars().collect();
    if distinct.len() < 5 {
        return Err(WeakPassword::TooRepetitive);
    }
    Ok(())
}

/// 32 symboles, sans I, O, 0 ni 1 qui se confondent à la lecture.
const CODE_ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// Dix symboles de 5 bits chacun, soit 50 bits d'aléa.
#[must_use]
pub fn code_from_random(bytes: [u8; 10]) -> String {
    bytes
        .iter()
        .filter_map(|b| CODE_ALPHABET.get(usize::from(b & 31)))
        .map(|b| char::from(*b))
        .collect()
}

/// Accepte les espaces, les tirets et les minuscules d'un code recopié à la main.
#[must_use]
pub fn normalize_code(raw: &str) -> String {
    raw.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn email_is_normalized() {
        assert_eq!(
            EmailAddress::parse("  Camille@Exemple.FR ")
                .unwrap()
                .as_str(),
            "camille@exemple.fr"
        );
    }

    #[test]
    fn bad_emails_are_rejected() {
        for raw in [
            "",
            "camille",
            "@exemple.fr",
            "a@b",
            "a b@exemple.fr",
            "a@exemple..fr",
            "a@@exemple.fr",
            "a\r\nBcc: x@y.fr",
            "a@-exemple.fr",
            ".a@exemple.fr",
        ] {
            assert_eq!(EmailAddress::parse(raw), Err(InvalidEmail), "{raw:?}");
        }
    }

    #[test]
    fn password_rules() {
        let email = EmailAddress::parse("camille@exemple.fr").unwrap();
        assert_eq!(check_password("court", &email), Err(WeakPassword::TooShort));
        assert_eq!(
            check_password(&"aZ3!x".repeat(30), &email),
            Err(WeakPassword::TooLong)
        );
        assert_eq!(
            check_password("CAMILLE-2026-ok", &email),
            Err(WeakPassword::ContainsEmail)
        );
        assert_eq!(
            check_password("aaaaaaaaaaaaaa", &email),
            Err(WeakPassword::TooRepetitive)
        );
        assert_eq!(check_password("quatre chevaux verts", &email), Ok(()));
    }

    proptest! {
        #[test]
        fn a_code_survives_manual_copy(bytes: [u8; 10]) {
            let code = code_from_random(bytes);
            prop_assert_eq!(code.len(), 10);
            let copied = format!("{} - {}", code[..5].to_lowercase(), &code[5..]);
            prop_assert_eq!(normalize_code(&copied), code);
        }

        #[test]
        fn email_parsing_never_panics(raw in ".*") {
            let _ = EmailAddress::parse(&raw);
        }
    }
}
