//! Critères de recherche.

use garde::Validate;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

macro_rules! text_enum {
    ($(#[$meta:meta])* $name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
        pub enum $name { $(#[serde(rename = $text)] $variant),+ }

        impl $name {
            #[must_use]
            pub fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $text),+ }
            }

            #[must_use]
            pub fn parse(raw: &str) -> Option<Self> {
                match raw { $($text => Some(Self::$variant),)+ _ => None }
            }
        }
    };
}

text_enum!(ContractType {
    Cdi => "cdi", Cdd => "cdd", Interim => "interim", Freelance => "freelance",
    Alternance => "alternance", Stage => "stage", Autre => "autre",
});
text_enum!(RemoteMode { SurSite => "sur_site", Hybride => "hybride", Total => "total" });

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Validate, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Criteria {
    #[garde(length(max = 10), inner(length(chars, min = 2, max = 120)))]
    pub job_titles: Vec<String>,
    #[garde(length(min = 1, max = 7))]
    pub contract_types: Vec<ContractType>,
    #[garde(length(min = 1, max = 3))]
    pub remote_modes: Vec<RemoteMode>,
    /// Divisions NAF sur deux chiffres, par exemple « 64 ».
    #[serde(default)]
    #[garde(length(max = 88), inner(custom(naf_division)))]
    pub excluded_sectors: Vec<String>,
    #[serde(default)]
    #[garde(length(max = 10), dive, custom(unique_locations))]
    pub locations: Vec<Location>,
    /// Suspend la sélection quotidienne sans rien effacer.
    #[serde(default)]
    #[garde(skip)]
    pub paused: bool,
    #[serde(default)]
    #[garde(dive)]
    pub private: PrivateCriteria,
}

impl Default for Criteria {
    fn default() -> Self {
        Self {
            job_titles: Vec::new(),
            contract_types: vec![ContractType::Cdi],
            remote_modes: vec![RemoteMode::SurSite, RemoteMode::Hybride, RemoteMode::Total],
            excluded_sectors: Vec::new(),
            locations: Vec::new(),
            paused: false,
            private: PrivateCriteria::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Validate, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Location {
    /// Code commune INSEE, par exemple « 69123 » ou « 2A004 ».
    #[garde(custom(insee_commune))]
    pub insee_code: String,
    #[garde(length(chars, min = 1, max = 120))]
    pub label: String,
    #[garde(range(min = -90.0, max = 90.0))]
    pub lat: f64,
    #[garde(range(min = -180.0, max = 180.0))]
    pub lon: f64,
    #[garde(range(min = 0, max = 200))]
    pub radius_km: i16,
}

/// Données chiffrées en base : elles révéleraient la situation du candidat.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Validate, ToSchema)]
#[serde(deny_unknown_fields, default)]
pub struct PrivateCriteria {
    /// Brut annuel, en euros.
    #[garde(range(min = 1, max = 2_000_000))]
    pub min_salary_eur: Option<i32>,
    #[garde(range(min = 1, max = 2_000_000), custom(not_below(self.min_salary_eur)))]
    pub expected_salary_eur: Option<i32>,
    /// Exclu d'office des sélections.
    #[garde(length(chars, min = 1, max = 160))]
    pub current_employer: Option<String>,
    #[garde(length(max = 100), inner(length(chars, min = 1, max = 160)))]
    pub excluded_companies: Vec<String>,
}

fn not_below(min: Option<i32>) -> impl FnOnce(&Option<i32>, &()) -> garde::Result {
    move |expected, ()| match (min, expected) {
        (Some(min), Some(expected)) if *expected < min => {
            Err(garde::Error::new("inférieur au salaire minimum"))
        }
        _ => Ok(()),
    }
}

fn naf_division(value: &str, _: &()) -> garde::Result {
    let valid = value.len() == 2
        && value.bytes().all(|b| b.is_ascii_digit())
        && value.parse::<u8>().is_ok_and(|n| (1..=99).contains(&n));
    if valid {
        Ok(())
    } else {
        Err(garde::Error::new("division NAF attendue sur deux chiffres"))
    }
}

fn insee_commune(value: &str, _: &()) -> garde::Result {
    let bytes = value.as_bytes();
    let valid = bytes.len() == 5
        && bytes.iter().enumerate().all(|(i, b)| {
            b.is_ascii_digit()
                || (i == 1 && bytes.first() == Some(&b'2') && matches!(b, b'A' | b'B'))
        });
    if valid {
        Ok(())
    } else {
        Err(garde::Error::new("code commune INSEE invalide"))
    }
}

fn unique_locations(value: &[Location], _: &()) -> garde::Result {
    let codes: std::collections::HashSet<&str> =
        value.iter().map(|l| l.insee_code.as_str()).collect();
    if codes.len() == value.len() {
        Ok(())
    } else {
        Err(garde::Error::new("lieu en double"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lyon() -> Location {
        Location {
            insee_code: "69123".into(),
            label: "Lyon".into(),
            lat: 45.76,
            lon: 4.84,
            radius_km: 30,
        }
    }

    #[test]
    fn defaults_are_valid() {
        assert!(Criteria::default().validate().is_ok());
    }

    #[test]
    fn corsican_codes_are_accepted() {
        let ajaccio = Location {
            insee_code: "2A004".into(),
            ..lyon()
        };
        assert!(ajaccio.validate().is_ok());
        for bad in ["6912", "A9123", "1A004", "2C004", "691234"] {
            assert!(
                Location {
                    insee_code: bad.into(),
                    ..lyon()
                }
                .validate()
                .is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn inconsistent_criteria_are_rejected() {
        let duplicate = Criteria {
            locations: vec![lyon(), lyon()],
            ..Criteria::default()
        };
        let no_contract = Criteria {
            contract_types: vec![],
            ..Criteria::default()
        };
        let sector = Criteria {
            excluded_sectors: vec!["00".into()],
            ..Criteria::default()
        };
        let salary = Criteria {
            private: PrivateCriteria {
                min_salary_eur: Some(60_000),
                expected_salary_eur: Some(50_000),
                ..PrivateCriteria::default()
            },
            ..Criteria::default()
        };
        for criteria in [duplicate, no_contract, sector, salary] {
            assert!(criteria.validate().is_err(), "{criteria:?}");
        }
    }

    #[test]
    fn text_forms_round_trip() {
        for raw in [
            "cdi",
            "cdd",
            "interim",
            "freelance",
            "alternance",
            "stage",
            "autre",
        ] {
            assert_eq!(
                ContractType::parse(raw).map(ContractType::as_str),
                Some(raw)
            );
        }
        assert_eq!(RemoteMode::parse("lunaire"), None);
    }
}
