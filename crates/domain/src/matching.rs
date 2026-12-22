//! Règles éliminatoires, gratuites et appliquées avant tout modèle de langage.
//!
//! Une information absente de l'offre n'élimine jamais : elle devient un point à vérifier.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    criteria::{Criteria, Location, RemoteMode},
    offer::Offer,
    text::{company_key, contains_words, normalize, same_company, stems},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    Contract,
    Remote,
    Location,
    Salary,
    Sector,
    Company,
    Title,
    Duplicate,
}

impl Rule {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Contract => "contract",
            Self::Remote => "remote",
            Self::Location => "location",
            Self::Salary => "salary",
            Self::Sector => "sector",
            Self::Company => "company",
            Self::Title => "title",
            Self::Duplicate => "duplicate",
        }
    }
}

/// Information que l'offre ne donne pas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ToCheck {
    Contract,
    Remote,
    Location,
    Salary,
    Company,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Rejected(Rule),
    Kept { to_check: Vec<ToCheck> },
}

enum Check {
    Pass,
    Fail,
    Unknown,
}

#[must_use]
pub fn evaluate(offer: &Offer, criteria: &Criteria) -> Verdict {
    let mut to_check = Vec::new();
    for (rule, missing, check) in [
        (Rule::Contract, ToCheck::Contract, contract(offer, criteria)),
        (Rule::Remote, ToCheck::Remote, remote(offer, criteria)),
        (Rule::Location, ToCheck::Location, location(offer, criteria)),
        (Rule::Salary, ToCheck::Salary, salary(offer, criteria)),
        (Rule::Company, ToCheck::Company, company(offer, criteria)),
    ] {
        match check {
            Check::Pass => {}
            Check::Fail => return Verdict::Rejected(rule),
            Check::Unknown => to_check.push(missing),
        }
    }
    if offer
        .sector_code
        .as_ref()
        .is_some_and(|code| criteria.excluded_sectors.contains(code))
    {
        return Verdict::Rejected(Rule::Sector);
    }
    if !title(offer, criteria) {
        return Verdict::Rejected(Rule::Title);
    }
    Verdict::Kept { to_check }
}

fn contract(offer: &Offer, criteria: &Criteria) -> Check {
    match offer.contract_type {
        None => Check::Unknown,
        Some(contract) if criteria.contract_types.contains(&contract) => Check::Pass,
        Some(_) => Check::Fail,
    }
}

fn remote(offer: &Offer, criteria: &Criteria) -> Check {
    match offer.remote_mode {
        Some(mode) if criteria.remote_modes.contains(&mode) => Check::Pass,
        Some(_) => Check::Fail,
        // Tous les modes conviennent : il n'y a rien à vérifier.
        None if criteria.remote_modes.len() >= 3 => Check::Pass,
        None => Check::Unknown,
    }
}

fn location(offer: &Offer, criteria: &Criteria) -> Check {
    if criteria.locations.is_empty() || offer.remote_mode == Some(RemoteMode::Total) {
        return Check::Pass;
    }
    let label = offer
        .location_label
        .as_deref()
        .map(normalize)
        .unwrap_or_default();
    let accepted = |wanted: &Location| {
        offer.insee_code.as_deref() == Some(wanted.insee_code.as_str())
            || contains_words(&label, &normalize(&wanted.label))
            || offer.coordinates.is_some_and(|point| {
                distance_km(point, (wanted.lat, wanted.lon)) <= f64::from(wanted.radius_km)
            })
    };
    if criteria.locations.iter().any(accepted) {
        Check::Pass
    } else if offer.coordinates.is_some() {
        Check::Fail
    } else {
        Check::Unknown
    }
}

fn salary(offer: &Offer, criteria: &Criteria) -> Check {
    let Some(wanted) = criteria.private.min_salary_eur else {
        return Check::Pass;
    };
    match (offer.salary.min, offer.salary.max) {
        (_, Some(max)) if max < wanted => Check::Fail,
        (_, Some(_)) => Check::Pass,
        (Some(min), None) if min >= wanted => Check::Pass,
        // « À partir de 45 000 » ne dit rien du maximum.
        _ => Check::Unknown,
    }
}

fn company(offer: &Offer, criteria: &Criteria) -> Check {
    let private = &criteria.private;
    let mut excluded = private
        .current_employer
        .iter()
        .chain(&private.excluded_companies)
        .peekable();
    if excluded.peek().is_none() {
        return Check::Pass;
    }
    match offer
        .company_name
        .as_deref()
        .filter(|name| !company_key(name).is_empty())
    {
        Some(name) if excluded.any(|other| same_company(name, other)) => Check::Fail,
        Some(_) => Check::Pass,
        // Offre anonyme : l'annonce cite parfois l'entreprise dans son texte.
        None => {
            let text = normalize(&format!("{} {}", offer.title, offer.description));
            if excluded.any(|other| contains_words(&text, &company_key(other))) {
                Check::Fail
            } else {
                Check::Unknown
            }
        }
    }
}

/// Les offres sont importées pour tous les comptes : celles d'un autre métier sont écartées ici.
/// Il suffit d'un métier recherché dont la moitié des mots est dans l'intitulé, ou tous dans l'annonce.
fn title(offer: &Offer, criteria: &Criteria) -> bool {
    let wanted: Vec<Vec<String>> = criteria
        .job_titles
        .iter()
        .map(|t| stems(t))
        .filter(|words| !words.is_empty())
        .collect();
    if wanted.is_empty() {
        return true;
    }
    let in_title = stems(&offer.title);
    let in_text = stems(&offer.description);
    wanted.iter().any(|words| {
        let found = words.iter().filter(|word| in_title.contains(word)).count();
        found * 2 >= words.len()
            || words
                .iter()
                .all(|word| in_title.contains(word) || in_text.contains(word))
    })
}

fn distance_km((lat1, lon1): (f64, f64), (lat2, lon2): (f64, f64)) -> f64 {
    let half = |a: f64, b: f64| ((b - a).to_radians() / 2.0).sin().powi(2);
    let h = half(lat1, lat2) + lat1.to_radians().cos() * lat2.to_radians().cos() * half(lon1, lon2);
    2.0 * 6371.0 * h.sqrt().min(1.0).asin()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        criteria::{ContractType, PrivateCriteria},
        offer::Salary,
    };
    use proptest::prelude::*;

    const LYON: (f64, f64) = (45.758, 4.835);
    const VILLEURBANNE: (f64, f64) = (45.771, 4.890);
    const PARIS: (f64, f64) = (48.857, 2.352);

    fn offer() -> Offer {
        Offer {
            source_offer_id: "1".into(),
            url: "https://exemple.fr/1".into(),
            title: "Contrôleuse de gestion (F/H)".into(),
            company_name: Some("Autre Exemple".into()),
            sector_code: Some("62".into()),
            contract_type: Some(ContractType::Cdi),
            remote_mode: Some(RemoteMode::Hybride),
            salary: Salary {
                min: Some(55_000),
                max: Some(65_000),
            },
            insee_code: Some("69266".into()),
            location_label: Some("69 - Villeurbanne".into()),
            coordinates: Some(VILLEURBANNE),
            description: "Suivi budgétaire et reporting.".into(),
            published_at: None,
            source_updated_at: None,
        }
    }

    fn criteria() -> Criteria {
        Criteria {
            job_titles: vec!["Contrôleur de gestion".into()],
            contract_types: vec![ContractType::Cdi],
            remote_modes: vec![RemoteMode::Hybride, RemoteMode::Total],
            excluded_sectors: vec!["64".into()],
            locations: vec![Location {
                insee_code: "69123".into(),
                label: "Lyon".into(),
                lat: LYON.0,
                lon: LYON.1,
                radius_km: 20,
            }],
            paused: false,
            private: PrivateCriteria {
                min_salary_eur: Some(58_000),
                expected_salary_eur: None,
                current_employer: Some("Exemple Industrie SA".into()),
                excluded_companies: vec!["Banque Fictive".into()],
            },
        }
    }

    fn kept(to_check: &[ToCheck]) -> Verdict {
        Verdict::Kept {
            to_check: to_check.to_vec(),
        }
    }

    #[test]
    fn a_compatible_offer_is_kept_without_reserve() {
        assert_eq!(evaluate(&offer(), &criteria()), kept(&[]));
    }

    #[test]
    fn each_rule_eliminates() {
        let cases = [
            (
                Offer {
                    contract_type: Some(ContractType::Cdd),
                    ..offer()
                },
                Rule::Contract,
            ),
            (
                Offer {
                    remote_mode: Some(RemoteMode::SurSite),
                    ..offer()
                },
                Rule::Remote,
            ),
            (
                Offer {
                    coordinates: Some(PARIS),
                    insee_code: Some("75056".into()),
                    location_label: Some("75 - Paris".into()),
                    ..offer()
                },
                Rule::Location,
            ),
            (
                Offer {
                    salary: Salary {
                        min: Some(45_000),
                        max: Some(57_999),
                    },
                    ..offer()
                },
                Rule::Salary,
            ),
            (
                Offer {
                    sector_code: Some("64".into()),
                    ..offer()
                },
                Rule::Sector,
            ),
            (
                Offer {
                    company_name: Some("Exemple Industrie France".into()),
                    ..offer()
                },
                Rule::Company,
            ),
            (
                Offer {
                    company_name: Some("BANQUE FICTIVE S.A.".into()),
                    ..offer()
                },
                Rule::Company,
            ),
            (
                Offer {
                    title: "Infirmier de nuit".into(),
                    ..offer()
                },
                Rule::Title,
            ),
        ];
        for (offer, rule) in cases {
            assert_eq!(
                evaluate(&offer, &criteria()),
                Verdict::Rejected(rule),
                "{offer:?}"
            );
        }
    }

    #[test]
    fn missing_information_never_eliminates() {
        let vague = Offer {
            company_name: None,
            sector_code: None,
            contract_type: None,
            remote_mode: None,
            salary: Salary::default(),
            insee_code: None,
            location_label: None,
            coordinates: None,
            ..offer()
        };
        assert_eq!(
            evaluate(&vague, &criteria()),
            kept(&[
                ToCheck::Contract,
                ToCheck::Remote,
                ToCheck::Location,
                ToCheck::Salary,
                ToCheck::Company
            ])
        );
    }

    #[test]
    fn an_anonymous_offer_naming_the_employer_is_rejected() {
        let hidden = Offer {
            company_name: None,
            description: "Exemple Industrie, leader de son secteur, recrute.".into(),
            ..offer()
        };
        assert_eq!(
            evaluate(&hidden, &criteria()),
            Verdict::Rejected(Rule::Company)
        );
    }

    #[test]
    fn full_remote_ignores_the_distance() {
        let far = Offer {
            remote_mode: Some(RemoteMode::Total),
            coordinates: Some(PARIS),
            insee_code: None,
            location_label: None,
            ..offer()
        };
        assert_eq!(evaluate(&far, &criteria()), kept(&[]));
    }

    #[test]
    fn an_open_salary_is_to_be_checked() {
        let open = Offer {
            salary: Salary {
                min: Some(45_000),
                max: None,
            },
            ..offer()
        };
        assert_eq!(evaluate(&open, &criteria()), kept(&[ToCheck::Salary]));
    }

    #[test]
    fn empty_criteria_accept_any_place_and_title() {
        let far = Offer {
            coordinates: Some(PARIS),
            title: "Infirmier".into(),
            ..offer()
        };
        assert_eq!(evaluate(&far, &Criteria::default()), kept(&[]));
    }

    #[test]
    fn distances_are_realistic() {
        assert!((distance_km(LYON, PARIS) - 392.0).abs() < 5.0);
        assert!(distance_km(LYON, LYON) < 0.001);
    }

    proptest! {
        /// Baisser ses prétentions ne fait jamais perdre une offre.
        #[test]
        fn a_lower_salary_wish_never_loses_an_offer(wish in 20_000..200_000i32, less in 0..19_000i32,
            max in 15_000..200_000i32) {
            let offer = Offer { salary: Salary { min: None, max: Some(max) }, ..offer() };
            let mut high = criteria();
            high.private.min_salary_eur = Some(wish);
            let mut low = high.clone();
            low.private.min_salary_eur = Some(wish - less);
            if evaluate(&offer, &high) == kept(&[]) {
                prop_assert_eq!(evaluate(&offer, &low), kept(&[]));
            }
        }
    }
}
