//! Identité et faits du profil. Un fait est la seule matière autorisée pour rédiger une lettre.

use garde::Validate;
use serde::{Deserialize, Deserializer, Serialize};
use thiserror::Error;
use utoipa::ToSchema;

use crate::text::{company_key, normalize};

pub const MAX_FACTS: i64 = 300;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Validate, ToSchema)]
#[serde(default)]
pub struct Identity {
    #[garde(length(chars, min = 1, max = 80))]
    pub first_name: Option<String>,
    #[garde(length(chars, min = 1, max = 80))]
    pub last_name: Option<String>,
    #[garde(custom(phone_number))]
    pub phone: Option<String>,
    #[garde(length(chars, min = 1, max = 120))]
    pub city: Option<String>,
    /// Titre professionnel, par exemple « Contrôleuse de gestion ».
    #[garde(length(chars, min = 1, max = 160))]
    pub headline: Option<String>,
    #[garde(length(max = 5), inner(custom(https_link)))]
    pub links: Vec<String>,
}

/// Champ absent : inchangé. Champ à `null` : effacé.
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
pub struct IdentityPatch {
    #[serde(deserialize_with = "present")]
    #[schema(value_type = Option<String>)]
    pub first_name: Option<Option<String>>,
    #[serde(deserialize_with = "present")]
    #[schema(value_type = Option<String>)]
    pub last_name: Option<Option<String>>,
    #[serde(deserialize_with = "present")]
    #[schema(value_type = Option<String>)]
    pub phone: Option<Option<String>>,
    #[serde(deserialize_with = "present")]
    #[schema(value_type = Option<String>)]
    pub city: Option<Option<String>>,
    #[serde(deserialize_with = "present")]
    #[schema(value_type = Option<String>)]
    pub headline: Option<Option<String>>,
    pub links: Option<Vec<String>>,
}

fn present<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

impl Identity {
    #[must_use]
    pub fn patched(self, patch: IdentityPatch) -> Self {
        Self {
            first_name: patch.first_name.unwrap_or(self.first_name),
            last_name: patch.last_name.unwrap_or(self.last_name),
            phone: patch.phone.unwrap_or(self.phone),
            city: patch.city.unwrap_or(self.city),
            headline: patch.headline.unwrap_or(self.headline),
            links: patch.links.unwrap_or(self.links),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Validate, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FactContent {
    Experience {
        #[garde(length(chars, min = 1, max = 160))]
        title: String,
        #[garde(length(chars, min = 1, max = 160))]
        company: String,
        #[garde(length(chars, min = 1, max = 120))]
        location: Option<String>,
        /// Au format AAAA-MM, ou AAAA si le mois est inconnu.
        #[garde(custom(year_month))]
        start: String,
        /// Absent si le poste est en cours.
        #[garde(inner(custom(year_month)), custom(not_before(start)))]
        end: Option<String>,
        #[garde(length(chars, min = 1, max = 4000))]
        description: Option<String>,
    },
    /// Résultat rattaché à une expérience.
    Achievement {
        #[garde(length(chars, min = 1, max = 1000))]
        text: String,
    },
    Education {
        #[garde(length(chars, min = 1, max = 200))]
        degree: String,
        #[garde(length(chars, min = 1, max = 200))]
        school: String,
        #[garde(range(min = 1950, max = 2100))]
        year: Option<i16>,
    },
    Skill {
        #[garde(length(chars, min = 1, max = 120))]
        name: String,
    },
    Language {
        #[garde(length(chars, min = 1, max = 60))]
        name: String,
        #[garde(skip)]
        level: LanguageLevel,
    },
    Certification {
        #[garde(length(chars, min = 1, max = 200))]
        name: String,
        #[garde(length(chars, min = 1, max = 200))]
        issuer: Option<String>,
        #[garde(range(min = 1950, max = 2100))]
        year: Option<i16>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub enum LanguageLevel {
    A1,
    A2,
    B1,
    B2,
    C1,
    C2,
    #[serde(rename = "natif")]
    Native,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum FactLinkError {
    #[error("un résultat doit être rattaché à une expérience")]
    AchievementNeedsExperience,
    #[error("seul un résultat peut être rattaché à un autre fait")]
    ParentNotAllowed,
}

impl FactContent {
    /// Tout le texte du fait, pour vérifier qu'une phrase s'appuie dessus.
    #[must_use]
    pub fn text(&self) -> String {
        let join = |parts: &[Option<&str>]| {
            parts
                .iter()
                .flatten()
                .copied()
                .collect::<Vec<_>>()
                .join(" \n ")
        };
        let year = |year: &Option<i16>| year.map(|y| y.to_string());
        match self {
            Self::Experience {
                title,
                company,
                location,
                start,
                end,
                description,
            } => join(&[
                Some(title),
                Some(company),
                location.as_deref(),
                Some(start),
                end.as_deref(),
                description.as_deref(),
            ]),
            Self::Achievement { text } => text.clone(),
            Self::Education {
                degree,
                school,
                year: y,
            } => join(&[Some(degree), Some(school), year(y).as_deref()]),
            Self::Skill { name } | Self::Language { name, .. } => name.clone(),
            Self::Certification {
                name,
                issuer,
                year: y,
            } => join(&[Some(name), issuer.as_deref(), year(y).as_deref()]),
        }
    }

    /// Deux faits de même clé disent la même chose.
    #[must_use]
    pub fn key(&self) -> String {
        let detail = match self {
            Self::Experience {
                title,
                company,
                start,
                ..
            } => {
                let year: String = start.chars().take(4).collect();
                format!("{}|{}|{year}", normalize(title), company_key(company))
            }
            Self::Achievement { text } => normalize(text),
            Self::Education { degree, school, .. } => {
                format!("{}|{}", normalize(degree), normalize(school))
            }
            Self::Skill { name }
            | Self::Language { name, .. }
            | Self::Certification { name, .. } => normalize(name),
        };
        format!("{}|{detail}", self.kind())
    }

    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Experience { .. } => "experience",
            Self::Achievement { .. } => "achievement",
            Self::Education { .. } => "education",
            Self::Skill { .. } => "skill",
            Self::Language { .. } => "language",
            Self::Certification { .. } => "certification",
        }
    }

    /// `parent_kind` est le type du fait parent, s'il existe et appartient au même compte.
    pub fn check_parent(&self, parent_kind: Option<&str>) -> Result<(), FactLinkError> {
        match (self, parent_kind) {
            (Self::Achievement { .. }, Some("experience")) => Ok(()),
            (Self::Achievement { .. }, _) => Err(FactLinkError::AchievementNeedsExperience),
            (_, None) => Ok(()),
            (_, Some(_)) => Err(FactLinkError::ParentNotAllowed),
        }
    }
}

fn year_month(value: &str, _: &()) -> garde::Result {
    let (year, month) = value.split_once('-').unwrap_or((value, "01"));
    let valid = year.len() == 4
        && month.len() == 2
        && year
            .bytes()
            .chain(month.bytes())
            .all(|b| b.is_ascii_digit())
        && year
            .parse::<u16>()
            .is_ok_and(|y| (1950..=2100).contains(&y))
        && month.parse::<u8>().is_ok_and(|m| (1..=12).contains(&m));
    if valid {
        Ok(())
    } else {
        Err(garde::Error::new("date attendue au format AAAA-MM ou AAAA"))
    }
}

fn not_before(start: &str) -> impl FnOnce(&Option<String>, &()) -> garde::Result + '_ {
    // Ces dates se comparent comme du texte, sur leur partie commune si un mois est inconnu.
    move |end, ()| match end {
        Some(end)
            if end
                .chars()
                .zip(start.chars())
                .find(|(e, s)| e != s)
                .is_some_and(|(e, s)| e < s) =>
        {
            Err(garde::Error::new("antérieure au début"))
        }
        _ => Ok(()),
    }
}

#[allow(clippy::ref_option)] // signature imposée par garde
fn phone_number(value: &Option<String>, _: &()) -> garde::Result {
    let Some(value) = value else { return Ok(()) };
    let digits = value.bytes().filter(u8::is_ascii_digit).count();
    let allowed = value.chars().enumerate().all(|(i, c)| {
        c.is_ascii_digit() || matches!(c, ' ' | '.' | '-' | '(' | ')') || (i == 0 && c == '+')
    });
    if allowed && (8..=15).contains(&digits) && value.len() <= 30 {
        Ok(())
    } else {
        Err(garde::Error::new("numéro de téléphone invalide"))
    }
}

fn https_link(value: &str, _: &()) -> garde::Result {
    let valid = value.len() <= 300
        && value
            .strip_prefix("https://")
            .is_some_and(|rest| rest.contains('.'))
        && !value.chars().any(|c| c.is_whitespace() || c.is_control());
    if valid {
        Ok(())
    } else {
        Err(garde::Error::new("lien https attendu"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn experience(start: &str, end: Option<&str>) -> FactContent {
        FactContent::Experience {
            title: "Contrôleuse de gestion".into(),
            company: "Exemple SA".into(),
            location: None,
            start: start.into(),
            end: end.map(Into::into),
            description: None,
        }
    }

    #[test]
    fn experience_dates_are_checked() {
        assert!(experience("2020-03", None).validate().is_ok());
        assert!(experience("2020-03", Some("2020-03")).validate().is_ok());
        assert!(experience("2020-03", Some("2020")).validate().is_ok());
        assert!(experience("2020", None).validate().is_ok());
        for (start, end) in [
            ("2020-13", None),
            ("2020-3", None),
            ("20", None),
            ("2020-03", Some("2019")),
            ("mars 2020", None),
            ("2020-03", Some("2020-02")),
            ("2020-03", Some("bientôt")),
        ] {
            assert!(
                experience(start, end).validate().is_err(),
                "{start} {end:?}"
            );
        }
    }

    #[test]
    fn only_achievements_have_a_parent() {
        let result = FactContent::Achievement {
            text: "Clôture réduite de 3 jours".into(),
        };
        assert_eq!(result.check_parent(Some("experience")), Ok(()));
        assert_eq!(
            result.check_parent(None),
            Err(FactLinkError::AchievementNeedsExperience)
        );
        assert_eq!(
            result.check_parent(Some("skill")),
            Err(FactLinkError::AchievementNeedsExperience)
        );
        assert_eq!(experience("2020-03", None).check_parent(None), Ok(()));
        assert_eq!(
            experience("2020-03", None).check_parent(Some("experience")),
            Err(FactLinkError::ParentNotAllowed)
        );
    }

    #[test]
    fn unknown_fields_are_refused() {
        let raw = r#"{"kind":"skill","name":"Excel","years":12}"#;
        assert!(serde_json::from_str::<FactContent>(raw).is_err());
    }

    #[test]
    fn a_patch_keeps_absent_fields_and_clears_null_ones() {
        let before = Identity {
            first_name: Some("Camille".into()),
            phone: Some("+33 6 00 00 00 00".into()),
            ..Identity::default()
        };
        let patch = serde_json::from_str(r#"{"phone":null,"city":"Lyon"}"#).unwrap();
        let after = before.patched(patch);
        assert_eq!(after.first_name.as_deref(), Some("Camille"));
        assert_eq!(after.phone, None);
        assert_eq!(after.city.as_deref(), Some("Lyon"));
    }

    #[test]
    fn identity_formats_are_checked() {
        let with_phone = |p: &str| Identity {
            phone: Some(p.into()),
            ..Identity::default()
        };
        assert!(with_phone("06 00 00 00 00").validate().is_ok());
        assert!(with_phone("12").validate().is_err());
        assert!(with_phone("06 00 00 00 00 <script>").validate().is_err());
        let with_link = |l: &str| Identity {
            links: vec![l.into()],
            ..Identity::default()
        };
        assert!(with_link("https://exemple.fr/camille").validate().is_ok());
        assert!(with_link("javascript:alert(1)").validate().is_err());
    }
}
