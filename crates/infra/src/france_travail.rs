//! Client de l'API Offres d'emploi v2 de France Travail.

use std::{sync::Arc, time::Duration};

use enunclic_domain::{
    criteria::ContractType,
    offer::{Offer, Salary, detect_remote},
};
use reqwest::{Client, StatusCode};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use thiserror::Error;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::{sync::Mutex, time::Instant};

use crate::settings::FranceTravailSettings;

const PAGE: usize = 150;
/// Les offres sont triées par date : au-delà, elles sont anciennes ou la recherche trop vague.
const MAX_PAGES: usize = 3;
/// L'API accepte 10 appels par seconde. On reste à 8.
const SPACING: Duration = Duration::from_millis(125);

#[derive(Debug, Error)]
pub enum FranceTravailError {
    #[error("client HTTPS impossible à créer, certificats racine absents ?")]
    Client,
    #[error("identifiants refusés")]
    Credentials,
    #[error("réponse {0}")]
    Status(u16),
    #[error("service injoignable")]
    Network,
    #[error("réponse illisible")]
    Format,
}

impl From<reqwest::Error> for FranceTravailError {
    fn from(error: reqwest::Error) -> Self {
        if error.is_decode() {
            Self::Format
        } else {
            Self::Network
        }
    }
}

type Result<T> = std::result::Result<T, FranceTravailError>;

/// Une recherche. Elle ne contient rien qui désigne un utilisateur.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Search {
    pub keywords: String,
    /// Code INSEE et rayon en kilomètres.
    pub place: Option<(String, i16)>,
}

#[derive(Clone)]
pub struct FranceTravail(Arc<Inner>);

struct Inner {
    http: Client,
    id: SecretString,
    secret: SecretString,
    token_url: String,
    api_url: String,
    token: Mutex<Option<(SecretString, Instant)>>,
    next_call: Mutex<Instant>,
}

#[derive(Deserialize)]
struct Token {
    access_token: SecretString,
    expires_in: u64,
}

impl FranceTravail {
    /// `None` si les identifiants ne sont pas configurés.
    pub fn new(settings: FranceTravailSettings) -> Result<Option<Self>> {
        let (Some(id), Some(secret)) = (settings.ft_client_id, settings.ft_client_secret) else {
            return Ok(None);
        };
        // Échoue notamment si le système n'a pas de certificats racine.
        let http = Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent("Enunclic/0.1")
            .build()
            .map_err(|_| FranceTravailError::Client)?;
        Ok(Some(Self(Arc::new(Inner {
            http,
            id,
            secret,
            token_url: settings.ft_token_url,
            api_url: settings.ft_api_url,
            token: Mutex::new(None),
            next_call: Mutex::new(Instant::now()),
        }))))
    }

    /// Offres publiées depuis un mois, les plus récentes d'abord.
    pub async fn search(&self, search: &Search) -> Result<Vec<Offer>> {
        let mut offers = Vec::new();
        for page in 0..MAX_PAGES {
            let range = format!("{}-{}", page * PAGE, page * PAGE + PAGE - 1);
            let mut query = vec![
                ("motsCles", search.keywords.clone()),
                ("publieeDepuis", "31".to_owned()),
                ("sort", "1".to_owned()),
                ("range", range),
            ];
            if let Some((commune, radius)) = &search.place {
                query.push(("commune", commune.clone()));
                query.push(("distance", radius.to_string()));
            }
            let response = self.get("/v2/offres/search", &query).await?;
            let status = response.status();
            match status {
                StatusCode::NO_CONTENT => break,
                StatusCode::OK | StatusCode::PARTIAL_CONTENT => {}
                _ => return Err(FranceTravailError::Status(status.as_u16())),
            }
            let results = response.json::<SearchResponse>().await?.resultats;
            let last = status == StatusCode::OK || results.len() < PAGE;
            offers.extend(results.into_iter().filter_map(RawOffer::into_offer));
            if last {
                break;
            }
        }
        Ok(offers)
    }

    /// Faux seulement si France Travail répond que l'offre n'existe plus.
    pub async fn still_exists(&self, id: &str) -> Result<bool> {
        let response = self.get(&format!("/v2/offres/{id}"), &[]).await?;
        match response.status() {
            StatusCode::OK => Ok(true),
            StatusCode::NO_CONTENT | StatusCode::NOT_FOUND | StatusCode::GONE => Ok(false),
            status => Err(FranceTravailError::Status(status.as_u16())),
        }
    }

    async fn get(&self, path: &str, query: &[(&str, String)]) -> Result<reqwest::Response> {
        let mut retried = false;
        loop {
            let token = self.token(retried).await?;
            self.wait_turn().await;
            let response = self
                .0
                .http
                .get(format!("{}{path}", self.0.api_url))
                .query(query)
                .bearer_auth(token.expose_secret())
                .send()
                .await?;
            match response.status() {
                StatusCode::UNAUTHORIZED if !retried => {}
                StatusCode::UNAUTHORIZED => return Err(FranceTravailError::Credentials),
                StatusCode::TOO_MANY_REQUESTS if !retried => {
                    let wait = response
                        .headers()
                        .get("retry-after")
                        .and_then(|value| value.to_str().ok()?.parse().ok())
                        .unwrap_or(1u64);
                    tokio::time::sleep(Duration::from_secs(wait.min(30))).await;
                }
                _ => return Ok(response),
            }
            retried = true;
        }
    }

    async fn token(&self, renew: bool) -> Result<SecretString> {
        let mut cached = self.0.token.lock().await;
        if let Some((token, expires)) = cached.as_ref()
            && !renew
            && *expires > Instant::now()
        {
            return Ok(token.clone());
        }
        let response = self
            .0
            .http
            .post(&self.0.token_url)
            .form(&[
                ("grant_type", "client_credentials"),
                ("client_id", self.0.id.expose_secret()),
                ("client_secret", self.0.secret.expose_secret()),
                ("scope", "api_offresdemploiv2 o2dsoffre"),
            ])
            .send()
            .await?;
        match response.status() {
            status if status.is_success() => {}
            StatusCode::BAD_REQUEST | StatusCode::UNAUTHORIZED => {
                return Err(FranceTravailError::Credentials);
            }
            status => return Err(FranceTravailError::Status(status.as_u16())),
        }
        let token: Token = response.json().await?;
        let lifetime = Duration::from_secs(token.expires_in.saturating_sub(60));
        *cached = Some((token.access_token.clone(), Instant::now() + lifetime));
        Ok(token.access_token)
    }

    /// Espace les appels, même s'ils viennent de plusieurs tâches.
    async fn wait_turn(&self) {
        let turn = {
            let mut next = self.0.next_call.lock().await;
            let turn = (*next).max(Instant::now());
            *next = turn + SPACING;
            turn
        };
        tokio::time::sleep_until(turn).await;
    }
}

#[derive(Deserialize)]
struct SearchResponse {
    #[serde(default)]
    resultats: Vec<RawOffer>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOffer {
    id: String,
    intitule: String,
    #[serde(default)]
    description: String,
    date_creation: Option<String>,
    date_actualisation: Option<String>,
    #[serde(default)]
    lieu_travail: RawPlace,
    #[serde(default)]
    entreprise: RawCompany,
    type_contrat: Option<String>,
    #[serde(default)]
    alternance: bool,
    #[serde(default)]
    salaire: RawSalary,
    secteur_activite: Option<String>,
}

#[derive(Default, Deserialize)]
struct RawPlace {
    libelle: Option<String>,
    latitude: Option<f64>,
    longitude: Option<f64>,
    commune: Option<String>,
}

#[derive(Default, Deserialize)]
struct RawCompany {
    nom: Option<String>,
}

#[derive(Default, Deserialize)]
struct RawSalary {
    libelle: Option<String>,
    commentaire: Option<String>,
}

impl RawOffer {
    fn into_offer(self) -> Option<Offer> {
        let filled = |text: Option<String>| text.filter(|text| !text.trim().is_empty());
        let date = |raw: Option<String>| OffsetDateTime::parse(&raw?, &Rfc3339).ok();
        // L'identifiant sert à construire une adresse : on n'accepte que sa forme habituelle.
        if self.id.is_empty()
            || self.id.len() > 40
            || !self.id.chars().all(|c| c.is_ascii_alphanumeric())
            || self.intitule.trim().is_empty()
        {
            return None;
        }
        let salary = [self.salaire.libelle, self.salaire.commentaire]
            .into_iter()
            .flatten()
            .map(|raw| Salary::parse(&raw))
            .find(|salary| *salary != Salary::default())
            .unwrap_or_default();
        Some(Offer {
            url: format!(
                "https://candidat.francetravail.fr/offres/recherche/detail/{}",
                self.id
            ),
            source_offer_id: self.id,
            remote_mode: detect_remote(&format!("{} {}", self.intitule, self.description)),
            title: self.intitule,
            company_name: filled(self.entreprise.nom),
            sector_code: self
                .secteur_activite
                .filter(|code| code.len() == 2 && code.bytes().all(|b| b.is_ascii_digit())),
            contract_type: if self.alternance {
                Some(ContractType::Alternance)
            } else {
                self.type_contrat.as_deref().map(contract)
            },
            salary,
            insee_code: filled(self.lieu_travail.commune),
            location_label: filled(self.lieu_travail.libelle),
            coordinates: self.lieu_travail.latitude.zip(self.lieu_travail.longitude),
            description: self.description,
            published_at: date(self.date_creation),
            source_updated_at: date(self.date_actualisation),
        })
    }
}

fn contract(code: &str) -> ContractType {
    match code {
        "CDI" | "DIN" => ContractType::Cdi,
        "CDD" | "SAI" => ContractType::Cdd,
        "MIS" => ContractType::Interim,
        "LIB" => ContractType::Freelance,
        _ => ContractType::Autre,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_minimal_offer_is_enough() {
        let raw: RawOffer =
            serde_json::from_str(r#"{"id":"199ABCD","intitule":"Comptable"}"#).unwrap();
        let offer = raw.into_offer().unwrap();
        assert_eq!(offer.contract_type, None);
        assert_eq!(offer.salary, Salary::default());
    }

    #[test]
    fn an_unusual_identifier_is_refused() {
        let raw: RawOffer =
            serde_json::from_str(r#"{"id":"../x","intitule":"Comptable"}"#).unwrap();
        assert!(raw.into_offer().is_none());
    }
}
