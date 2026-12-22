//! Imite l'API Offres d'emploi de France Travail, pour le développement et les tests.
//! Toutes les offres et entreprises sont inventées.

use std::{
    collections::HashSet,
    sync::{Arc, Mutex, PoisonError},
};

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use enunclic_domain::text::{normalize, stems};
use serde::Deserialize;
use serde_json::{Value, json};
use time::{Duration, OffsetDateTime, format_description::well_known::Rfc3339};

const TOKEN: &str = "jeton-fictif";

struct City {
    name: &'static str,
    insee: &'static str,
    lat: f64,
    lon: f64,
}
const LYON: City = City {
    name: "69 - Lyon",
    insee: "69123",
    lat: 45.758,
    lon: 4.835,
};
const VILLEURBANNE: City = City {
    name: "69 - Villeurbanne",
    insee: "69266",
    lat: 45.771,
    lon: 4.890,
};
const GRENOBLE: City = City {
    name: "38 - Grenoble",
    insee: "38185",
    lat: 45.187,
    lon: 5.735,
};
const PARIS: City = City {
    name: "75 - Paris",
    insee: "75056",
    lat: 48.857,
    lon: 2.352,
};
const NANTES: City = City {
    name: "44 - Nantes",
    insee: "44109",
    lat: 47.218,
    lon: -1.554,
};

type Row = (
    &'static str,         // intitulé
    Option<&'static str>, // entreprise
    &'static City,
    &'static str, // contrat
    &'static str, // salaire
    &'static str, // division NAF
    &'static str, // description
);

const OFFERS: [Row; 16] = [
    (
        "Contrôleur de gestion (H/F)",
        Some("Mécanique du Rhône"),
        &LYON,
        "CDI",
        "Annuel de 58000.0 Euros à 66000.0 Euros sur 12.0 mois",
        "28",
        "Reporting mensuel, budgets et clôtures. Deux jours de télétravail par semaine.",
    ),
    (
        "Responsable contrôle de gestion (H/F)",
        Some("Tissages Fictifs"),
        &VILLEURBANNE,
        "CDI",
        "Annuel de 62000.0 Euros à 72000.0 Euros sur 13.0 mois",
        "13",
        "Encadrement de quatre personnes. Télétravail partiel possible.",
    ),
    (
        "Contrôleur de gestion industriel (H/F)",
        Some("Fonderie Imaginaire"),
        &GRENOBLE,
        "CDI",
        "Annuel de 60000.0 Euros à 65000.0 Euros sur 12.0 mois",
        "24",
        "Suivi des coûts de production. Poste sur site, pas de télétravail.",
    ),
    (
        "Contrôleur de gestion (H/F)",
        Some("Banque Fictive"),
        &LYON,
        "CDI",
        "Annuel de 65000.0 Euros à 75000.0 Euros sur 12.0 mois",
        "64",
        "Pilotage de la performance. Télétravail deux jours.",
    ),
    (
        "Contrôleur de gestion junior (H/F)",
        Some("Transports Inventés"),
        &LYON,
        "CDI",
        "Annuel de 32000.0 Euros à 36000.0 Euros sur 12.0 mois",
        "49",
        "Première expérience acceptée. Télétravail un jour.",
    ),
    (
        "Contrôleur de gestion (H/F)",
        Some("Conseil Imaginé"),
        &LYON,
        "CDD",
        "Mensuel de 4500.0 Euros à 5000.0 Euros sur 12.0 mois",
        "70",
        "Remplacement de neuf mois. Télétravail possible.",
    ),
    (
        "Contrôleur de gestion sociale (H/F)",
        None,
        &VILLEURBANNE,
        "CDI",
        "",
        "",
        "Notre client, un groupe de services, recrute. Télétravail deux jours.",
    ),
    (
        "Contrôleur financier (H/F)",
        Some("Logiciels Fabulés"),
        &PARIS,
        "CDI",
        "Annuel de 70000.0 Euros à 80000.0 Euros sur 12.0 mois",
        "62",
        "Contrôle de gestion et finance. Poste en 100 % télétravail.",
    ),
    (
        "Contrôleur de gestion (H/F)",
        Some("Assurances Fictives"),
        &PARIS,
        "CDI",
        "Annuel de 60000.0 Euros à 70000.0 Euros sur 12.0 mois",
        "65",
        "Budget et prévisions. Télétravail deux jours.",
    ),
    (
        "Contrôleur de gestion en alternance (H/F)",
        Some("Énergie Imaginaire"),
        &LYON,
        "CDD",
        "",
        "35",
        "Contrat d'apprentissage de douze mois.",
    ),
    (
        "Développeur Rust (H/F)",
        Some("Logiciels Fabulés"),
        &LYON,
        "CDI",
        "Annuel de 55000.0 Euros à 70000.0 Euros sur 12.0 mois",
        "62",
        "Services web et traitements asynchrones. Télétravail trois jours.",
    ),
    (
        "Ingénieur logiciel backend (H/F)",
        Some("Données Inventées"),
        &NANTES,
        "CDI",
        "Annuel de 50000.0 Euros à 60000.0 Euros sur 12.0 mois",
        "62",
        "Rust, PostgreSQL. Full remote possible.",
    ),
    (
        "Chef de projet informatique (H/F)",
        Some("Conseil Imaginé"),
        &PARIS,
        "CDI",
        "Annuel de 52000.0 Euros à 62000.0 Euros sur 12.0 mois",
        "70",
        "Pilotage de projets. Télétravail deux jours.",
    ),
    (
        "Directeur administratif et financier (H/F)",
        Some("Mécanique du Rhône"),
        &LYON,
        "CDI",
        "Annuel de 85000.0 Euros à 100000.0 Euros sur 12.0 mois",
        "28",
        "Membre du comité de direction. Télétravail ponctuel.",
    ),
    (
        "Responsable ressources humaines (H/F)",
        Some("Tissages Fictifs"),
        &VILLEURBANNE,
        "CDI",
        "Annuel de 50000.0 Euros à 58000.0 Euros sur 12.0 mois",
        "13",
        "Recrutement et relations sociales. Télétravail un jour.",
    ),
    (
        "Contrôleur de gestion H/F",
        Some("MECANIQUE DU RHONE SAS"),
        &LYON,
        "CDI",
        "Annuel de 58000.0 Euros à 66000.0 Euros sur 12.0 mois",
        "28",
        "Même poste que l'annonce directe, publié par un partenaire. Télétravail partiel.",
    ),
];

#[derive(Clone, Default)]
pub struct Fake(Arc<Mutex<HashSet<String>>>);

impl Fake {
    /// Fait disparaître une offre, comme si le poste était pourvu.
    pub fn remove(&self, id: &str) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id.to_owned());
    }

    fn is_removed(&self, id: &str) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(id)
    }

    pub fn router(self) -> Router {
        Router::new()
            .route("/token", post(|| async {
                Json(json!({ "access_token": TOKEN, "expires_in": 1499, "token_type": "Bearer" }))
            }))
            .route("/v2/offres/search", get(search))
            .route("/v2/offres/{id}", get(detail))
            .route("/fictif/retirer/{id}", post(|State(fake): State<Self>, Path(id): Path<String>| async move {
                fake.remove(&id);
                StatusCode::NO_CONTENT
            }))
            .with_state(self)
    }
}

fn id(index: usize) -> String {
    format!("900FIC{index:02}")
}

fn body(index: usize, row: &Row) -> Value {
    let (title, company, city, contract, salary, sector, description) = row;
    let created = OffsetDateTime::now_utc() - Duration::days(i64::try_from(index).unwrap_or(0));
    let created = created.format(&Rfc3339).unwrap_or_default();
    let mut offer = json!({
        "id": id(index),
        "intitule": title,
        "description": description,
        "dateCreation": created,
        "dateActualisation": created,
        "lieuTravail": { "libelle": city.name, "latitude": city.lat, "longitude": city.lon, "commune": city.insee },
        "entreprise": {},
        "typeContrat": contract,
        "alternance": title.contains("alternance"),
        "salaire": {},
    });
    if let Some(company) = company {
        offer["entreprise"]["nom"] = json!(company);
    }
    if !salary.is_empty() {
        offer["salaire"]["libelle"] = json!(salary);
    }
    if !sector.is_empty() {
        offer["secteurActivite"] = json!(sector);
    }
    offer
}

fn authorized(headers: &HeaderMap) -> bool {
    headers
        .get(header::AUTHORIZATION)
        .is_some_and(|value| value == format!("Bearer {TOKEN}").as_str())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchQuery {
    mots_cles: Option<String>,
    commune: Option<String>,
    distance: Option<f64>,
    range: Option<String>,
}

async fn search(
    State(fake): State<Fake>,
    headers: HeaderMap,
    Query(query): Query<SearchQuery>,
) -> Response {
    if !authorized(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let cities = [&LYON, &VILLEURBANNE, &GRENOBLE, &PARIS, &NANTES];
    let center = match &query.commune {
        Some(code) => match cities.iter().find(|city| city.insee == code) {
            Some(city) => Some(*city),
            None => return StatusCode::BAD_REQUEST.into_response(),
        },
        None => None,
    };
    let words = stems(query.mots_cles.as_deref().unwrap_or_default());
    let radius = query.distance.unwrap_or(10.0);
    let found: Vec<Value> = OFFERS
        .iter()
        .enumerate()
        .filter(|(index, _)| !fake.is_removed(&id(*index)))
        .filter(|(_, row)| {
            let text = stems(&normalize(&format!("{} {}", row.0, row.6)));
            words.iter().all(|word| text.contains(word))
        })
        .filter(|(_, row)| center.is_none_or(|center| near(center, row.2, radius)))
        .map(|(index, row)| body(index, row))
        .collect();
    if found.is_empty() {
        return StatusCode::NO_CONTENT.into_response();
    }
    let (first, last) = query
        .range
        .as_deref()
        .and_then(|range| range.split_once('-'))
        .and_then(|(a, b)| Some((a.parse::<usize>().ok()?, b.parse::<usize>().ok()?)))
        .unwrap_or((0, 149));
    let total = found.len();
    let page: Vec<Value> = found
        .into_iter()
        .skip(first)
        .take(last.saturating_sub(first) + 1)
        .collect();
    let status = if first + page.len() < total {
        StatusCode::PARTIAL_CONTENT
    } else {
        StatusCode::OK
    };
    (status, Json(json!({ "resultats": page }))).into_response()
}

async fn detail(
    State(fake): State<Fake>,
    headers: HeaderMap,
    Path(wanted): Path<String>,
) -> Response {
    if !authorized(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match OFFERS
        .iter()
        .enumerate()
        .find(|(index, _)| id(*index) == wanted)
    {
        Some((index, row)) if !fake.is_removed(&wanted) => Json(body(index, row)).into_response(),
        _ => StatusCode::NO_CONTENT.into_response(),
    }
}

/// Distance approchée, suffisante à l'échelle de la France.
fn near(a: &City, b: &City, radius: f64) -> bool {
    let (y, x) = ((a.lat - b.lat) * 111.0, (a.lon - b.lon) * 77.0);
    y.hypot(x) <= radius
}
