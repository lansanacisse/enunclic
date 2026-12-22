//! Une offre et la lecture de ses champs écrits en texte libre.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::{
    criteria::{ContractType, RemoteMode},
    text::{company_key, normalize},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfferSource {
    FranceTravail,
    Apec,
    Wttj,
    Hellowork,
    Email,
    /// Page quelconque, par exemple le site de l'entreprise.
    Page,
}

impl OfferSource {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FranceTravail => "france_travail",
            Self::Apec => "apec",
            Self::Wttj => "wttj",
            Self::Hellowork => "hellowork",
            Self::Email => "email",
            Self::Page => "page",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    pub source_offer_id: String,
    pub url: String,
    pub title: String,
    pub company_name: Option<String>,
    /// Division NAF sur deux chiffres.
    pub sector_code: Option<String>,
    pub contract_type: Option<ContractType>,
    pub remote_mode: Option<RemoteMode>,
    pub salary: Salary,
    pub insee_code: Option<String>,
    pub location_label: Option<String>,
    pub coordinates: Option<(f64, f64)>,
    pub description: String,
    pub published_at: Option<OffsetDateTime>,
    pub source_updated_at: Option<OffsetDateTime>,
}

impl Offer {
    /// Texte identique pour une même offre publiée sur deux sites.
    /// Sans entreprise, rien ne prouve qu'il s'agit de la même : l'identifiant la rend unique.
    #[must_use]
    pub fn fingerprint_text(&self) -> String {
        let title: Vec<String> = normalize(&self.title)
            .split(' ')
            .filter(|word| !matches!(*word, "h" | "f" | "x" | "m" | "hf" | "fh"))
            .map(str::to_owned)
            .collect();
        let company = self
            .company_name
            .as_deref()
            .map(company_key)
            .filter(|key| !key.is_empty());
        let place = self
            .location_label
            .as_deref()
            .map(place_key)
            .filter(|key| !key.is_empty())
            .or_else(|| self.insee_code.clone())
            .unwrap_or_default();
        match company {
            Some(company) => format!("{}|{company}|{place}", title.join(" ")),
            None => format!("{}||{place}|{}", title.join(" "), self.url),
        }
    }
}

/// « 69 - Lyon 3e Arrondissement » et « Lyon (69) » donnent « lyon ».
fn place_key(label: &str) -> String {
    normalize(label)
        .split(' ')
        .filter(|word| !word.starts_with(|c: char| c.is_ascii_digit()) && *word != "arrondissement")
        .collect::<Vec<_>>()
        .join(" ")
}

/// Salaire brut annuel, en euros.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Salary {
    pub min: Option<i32>,
    pub max: Option<i32>,
}

const HOURS_PER_YEAR: f64 = 1820.0; // 35 heures sur 52 semaines
const PLAUSIBLE: std::ops::RangeInclusive<f64> = 10_000.0..=1_000_000.0;

impl Salary {
    /// Lit par exemple « Mensuel de 2500.0 Euros à 3000.0 Euros sur 13.0 mois » ou « 45-55 K€ ».
    /// Renvoie un salaire vide dans le doute : une offre ne doit pas être écartée par erreur.
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        let text = raw.to_lowercase().replace(['\u{a0}', '\u{202f}'], " ");
        let (amounts, months) = match text.split_once(" sur ") {
            Some((amounts, rest)) => (amounts, numbers(rest).first().copied()),
            None => (text.as_str(), None),
        };
        let mut found = numbers(amounts);
        // « 45-55 K€ » : l'unité ne suit que le dernier nombre.
        if let [first, second, ..] = found.as_mut_slice()
            && *first < 1000.0
            && *second >= 10_000.0
        {
            *first *= 1000.0;
        }
        let has = |words: &[&str]| words.iter().any(|word| amounts.contains(word));
        let factor = if has(&["annuel", "/an", "par an", "/ an"]) {
            1.0
        } else if has(&["mensuel", "/mois", "par mois", "/ mois"]) {
            months.filter(|m| (12.0..=18.0).contains(m)).unwrap_or(12.0)
        } else if has(&["horaire", "/h", "par heure", "de l'heure", "/ h"]) {
            HOURS_PER_YEAR
        } else {
            1.0
        };
        let mut yearly = found
            .into_iter()
            .map(|amount| amount * factor)
            .filter(|amount| PLAUSIBLE.contains(amount))
            .take(2)
            .map(|amount| {
                #[allow(clippy::cast_possible_truncation)] // borné par PLAUSIBLE
                let rounded = amount.round() as i32;
                rounded
            });
        match (yearly.next(), yearly.next()) {
            (Some(a), Some(b)) => Self {
                min: Some(a.min(b)),
                max: Some(a.max(b)),
            },
            (Some(only), None) if has(&["partir de", "minimum", "dès "]) => Self {
                min: Some(only),
                max: None,
            },
            (Some(only), None) if has(&["jusqu", "maximum"]) => Self {
                min: None,
                max: Some(only),
            },
            (Some(only), None) => Self {
                min: Some(only),
                max: Some(only),
            },
            _ => Self::default(),
        }
    }
}

/// Nombres d'un texte. Accepte « 45 000 », « 45.000 », « 2500,50 » et « 45k ».
fn numbers(text: &str) -> Vec<f64> {
    let chars: Vec<char> = text.chars().collect();
    let digit = |i: usize| chars.get(i).is_some_and(char::is_ascii_digit);
    // Trois chiffres exactement après un séparateur : ce sont des milliers.
    let thousands = |i: usize| digit(i + 1) && digit(i + 2) && digit(i + 3) && !digit(i + 4);
    let mut found = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !digit(i) {
            i += 1;
            continue;
        }
        let mut number = String::new();
        while let Some(&c) = chars.get(i) {
            if c.is_ascii_digit() {
                number.push(c);
            } else if matches!(c, ' ' | '.' | ',') && thousands(i) {
                // Séparateur de milliers, ignoré.
            } else if matches!(c, '.' | ',') && digit(i + 1) && !number.contains('.') {
                number.push('.');
            } else {
                break;
            }
            i += 1;
        }
        let mut next = i;
        while chars.get(next) == Some(&' ') {
            next += 1;
        }
        let kilo = chars.get(next) == Some(&'k')
            && !chars
                .get(next + 1)
                .is_some_and(|c| c.is_alphabetic() && *c != 'e');
        if let Ok(value) = number.parse::<f64>() {
            found.push(if kilo { value * 1000.0 } else { value });
        }
    }
    found
}

/// Cherche le télétravail dans l'annonce. `None` si elle n'en parle pas.
#[must_use]
pub fn detect_remote(text: &str) -> Option<RemoteMode> {
    let text = normalize(text);
    let has = |phrases: &[&str]| phrases.iter().any(|phrase| text.contains(phrase));
    if has(&[
        "pas de teletravail",
        "sans teletravail",
        "teletravail impossible",
        "teletravail non",
        "aucun teletravail",
        "pas eligible au teletravail",
        "non eligible au teletravail",
        "pas ouvert au teletravail",
        "teletravail n est pas",
    ]) {
        Some(RemoteMode::SurSite)
    } else if has(&[
        "full remote",
        "100 remote",
        "100 teletravail",
        "100 en teletravail",
        "teletravail total",
        "teletravail complet",
        "teletravail a 100",
        "teletravail 100",
        "entierement en teletravail",
    ]) {
        Some(RemoteMode::Total)
    } else if has(&[
        "teletravail",
        "travail hybride",
        "mode hybride",
        "remote partiel",
    ]) {
        Some(RemoteMode::Hybride)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn salary(raw: &str) -> (Option<i32>, Option<i32>) {
        let salary = Salary::parse(raw);
        (salary.min, salary.max)
    }

    #[test]
    fn salaries_become_yearly_gross() {
        for (raw, expected) in [
            (
                "Annuel de 45000.0 Euros à 55000.0 Euros sur 12.0 mois",
                (Some(45_000), Some(55_000)),
            ),
            (
                "Annuel de 45000.0 Euros sur 13.0 mois",
                (Some(45_000), Some(45_000)),
            ),
            (
                "Mensuel de 2500.0 Euros à 3000.0 Euros sur 13.0 mois",
                (Some(32_500), Some(39_000)),
            ),
            ("Mensuel de 2500,50 Euros", (Some(30_006), Some(30_006))),
            (
                "Horaire de 12.5 Euros à 14 Euros sur 12.0 mois",
                (Some(22_750), Some(25_480)),
            ),
            ("45-55 K€", (Some(45_000), Some(55_000))),
            (
                "Entre 45 k€ et 55 k€ brut annuel",
                (Some(45_000), Some(55_000)),
            ),
            (
                "45 000 - 55\u{202f}000 € par an",
                (Some(45_000), Some(55_000)),
            ),
            ("À partir de 50 000 €", (Some(50_000), None)),
            ("Jusqu'à 60k€", (None, Some(60_000))),
        ] {
            assert_eq!(salary(raw), expected, "{raw}");
        }
    }

    #[test]
    fn a_doubtful_salary_is_left_empty() {
        for raw in [
            "",
            "Selon profil",
            "Autre",
            "13e mois, tickets restaurant",
            "35 heures",
        ] {
            assert_eq!(salary(raw), (None, None), "{raw}");
        }
    }

    #[test]
    fn remote_work_is_read_from_the_text() {
        for (raw, expected) in [
            (
                "2 jours de télétravail par semaine",
                Some(RemoteMode::Hybride),
            ),
            ("Poste 100 % télétravail", Some(RemoteMode::Total)),
            ("Full-remote possible", Some(RemoteMode::Total)),
            ("Pas de télétravail sur ce poste", Some(RemoteMode::SurSite)),
            ("Vente de véhicules hybrides", None),
            ("Poste basé à Lyon", None),
        ] {
            assert_eq!(detect_remote(raw), expected, "{raw}");
        }
    }

    fn offer(title: &str, company: Option<&str>, place: &str, url: &str) -> Offer {
        Offer {
            source_offer_id: "1".into(),
            url: url.into(),
            title: title.into(),
            company_name: company.map(Into::into),
            sector_code: None,
            contract_type: None,
            remote_mode: None,
            salary: Salary::default(),
            insee_code: None,
            location_label: Some(place.into()),
            coordinates: None,
            description: String::new(),
            published_at: None,
            source_updated_at: None,
        }
    }

    #[test]
    fn the_same_offer_on_two_sites_has_one_fingerprint() {
        let one = offer(
            "Contrôleur de gestion (H/F)",
            Some("Exemple SA"),
            "69 - Lyon 3e Arrondissement",
            "a",
        );
        let two = offer(
            "Contrôleur de gestion F/H",
            Some("EXEMPLE"),
            "Lyon (69)",
            "b",
        );
        assert_eq!(one.fingerprint_text(), two.fingerprint_text());
        let anonymous = |url| offer("Contrôleur de gestion", None, "Lyon", url).fingerprint_text();
        assert_ne!(anonymous("a"), anonymous("b"));
    }

    proptest! {
        #[test]
        fn a_salary_is_always_ordered_and_plausible(raw in ".{0,80}") {
            let Salary { min, max } = Salary::parse(&raw);
            if let (Some(min), Some(max)) = (min, max) { prop_assert!(min <= max); }
            for value in [min, max].into_iter().flatten() {
                prop_assert!((10_000..=1_000_000).contains(&value));
            }
        }
    }
}
