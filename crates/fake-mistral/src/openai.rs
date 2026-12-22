//! Imite la connexion à ChatGPT et l'API Responses, aussi strictement que la documentation d'OpenAI :
//! un paramètre inattendu est refusé.

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, PoisonError},
    time::{SystemTime, UNIX_EPOCH},
};

use axum::{
    Form, Json, Router,
    extract::{Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Clé inventée pour ce faux service. Elle ne protège rien.
const KEY: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgigHER8VdRIHtLBgn4XrIaoLrPDMwUut7d5B+rTJQReihRANCAAQDnDt/m+KVWumzm0HXv+Vk4XWIYVnTGb6U+xiBk4Mi3rapRuSSIeLB21bTDT28s0a7udVbfcSQGBk1lFHMUd1m";
const JWK_X: &str = "A5w7f5vilVrps5tB17_lZOF1iGFZ0xm-lPsYgZODIt4";
const JWK_Y: &str = "tqlG5JIh4sHbVtMNPbyzRru51Vt9xJAYGTWUUcxR3WY";
const RESOURCE: &str = "https://api.openai.com/v1";
const PLAN: &str = "chatgpt.tokens.use.direct";

type Params = HashMap<String, String>;

#[derive(Default)]
struct Store {
    /// Demandes en attente, par code.
    codes: HashMap<String, Params>,
    clients: HashSet<String>,
    /// Jetons valables, avec leur client.
    refresh: HashMap<String, String>,
    access: HashSet<String>,
}

type Shared = Arc<Mutex<Store>>;

pub fn router() -> Router {
    Router::new()
        .route("/.well-known/openid-configuration", get(discovery))
        .route("/jwks", get(jwks))
        .route("/api/accounts/authorize", get(authorize))
        .route("/api/accounts/oauth/token", post(token))
        .route("/revoke", post(revoke))
        .route("/v1/models", get(models))
        .route("/v1/responses", post(responses))
        .with_state(Shared::default())
}

fn open(store: &Shared) -> std::sync::MutexGuard<'_, Store> {
    store.lock().unwrap_or_else(PoisonError::into_inner)
}

fn random() -> String {
    let mut bytes = [0u8; 16];
    // Un faux service n'a pas besoin de vrai hasard, seulement de valeurs différentes.
    getrandom::fill(&mut bytes).ok();
    URL_SAFE_NO_PAD.encode(bytes)
}

fn refuse(code: &str) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({ "error": code }))).into_response()
}

async fn discovery(headers: HeaderMap) -> Json<Value> {
    let host = headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok())
        .unwrap_or_default();
    Json(json!({
        "issuer": "https://openai.exemple",
        "jwks_uri": format!("http://{host}/jwks"),
        "revocation_endpoint": format!("http://{host}/revoke"),
    }))
}

async fn jwks() -> Json<Value> {
    Json(
        json!({ "keys": [{ "kty": "EC", "crv": "P-256", "alg": "ES256", "use": "sig", "kid": "essai",
        "x": JWK_X, "y": JWK_Y }] }),
    )
}

/// Page de connexion inventée. Chaque choix est un lien qui ramène à Enunclic.
async fn authorize(State(store): State<Shared>, Query(query): Query<Params>) -> Response {
    let given = |name: &str| query.get(name).map(String::as_str).unwrap_or_default();
    let mut data = open(&store);
    let first = given("client_id") == "dynamic_agent_client";
    let valid = given("response_type") == "code"
        && given("redirect_uri").starts_with("http://127.0.0.1:")
        && given("resource") == RESOURCE
        && given("scope").contains(PLAN)
        && given("code_challenge_method") == "S256"
        && given("ext_agent_host_id").starts_with("urn:uuid:")
        && !given("state").is_empty()
        && first != given("agent_name_hint").is_empty()
        && (first || data.clients.contains(given("client_id")));
    if !valid {
        return refuse("invalid_request");
    }
    let client = if first {
        format!("oaiapp_{}", random())
    } else {
        given("client_id").to_owned()
    };
    data.clients.insert(client.clone());
    let mut link = |plan: bool| {
        let code = random();
        let mut request = query.clone();
        request.insert("client".into(), client.clone());
        request.insert("plan".into(), plan.to_string());
        data.codes.insert(code.clone(), request);
        format!(
            "{}?code={code}&state={}&client_id={client}",
            given("redirect_uri"),
            given("state")
        )
    };
    let (plus, free) = (link(true), link(false));
    let refused = format!(
        "{}?error=access_denied&state={}",
        given("redirect_uri"),
        given("state")
    );
    Html(format!(
        "<!doctype html><html lang=\"fr\"><meta charset=\"utf-8\"><title>Fausse connexion</title>\
         <h1>Fausse page de connexion, pour les essais</h1>\
         <p><a id=\"plus\" href=\"{plus}\">Continuer avec un compte Plus</a></p>\
         <p><a id=\"gratuit\" href=\"{free}\">Continuer avec un compte gratuit</a></p>\
         <p><a id=\"refus\" href=\"{refused}\">Refuser</a></p></html>"
    ))
    .into_response()
}

async fn token(State(store): State<Shared>, Form(form): Form<Params>) -> Response {
    let given = |name: &str| form.get(name).map(String::as_str).unwrap_or_default();
    let client = given("client_id").to_owned();
    if given("resource") != RESOURCE {
        return refuse("invalid_target");
    }
    let mut data = open(&store);
    let mut reply = json!({ "token_type": "Bearer" });
    let plan = match given("grant_type") {
        "authorization_code" => {
            let Some(request) = data.codes.remove(given("code")) else {
                return refuse("invalid_grant");
            };
            let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(given("code_verifier")));
            if request.get("code_challenge") != Some(&challenge)
                || request.get("client") != Some(&client)
                || request.get("redirect_uri").map(String::as_str) != Some(given("redirect_uri"))
            {
                return refuse("invalid_grant");
            }
            reply["id_token"] = id_token(&client, request.get("nonce")).into();
            request.get("plan").is_some_and(|plan| plan == "true")
        }
        // Chaque jeton de renouvellement ne sert qu'une fois.
        "refresh_token" => {
            if data.refresh.remove(given("refresh_token")) != Some(client.clone()) {
                return refuse("invalid_grant");
            }
            true
        }
        _ => return refuse("unsupported_grant_type"),
    };
    let (access, refresh) = (random(), random());
    data.access.insert(access.clone());
    data.refresh.insert(refresh.clone(), client);
    reply["access_token"] = access.into();
    reply["refresh_token"] = refresh.into();
    // Très court, pour que chaque demande passe par un renouvellement.
    reply["expires_in"] = 30.into();
    reply["scope"] = if plan {
        format!("openid profile email offline_access resource.invoke {PLAN}").into()
    } else {
        "openid profile email".into()
    };
    Json(reply).into_response()
}

fn id_token(client: &str, nonce: Option<&String>) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    let mut header = Header::new(Algorithm::ES256);
    header.kid = Some("essai".into());
    let claims = json!({
        "iss": "https://openai.exemple", "aud": client, "sub": "user-essai", "nonce": nonce,
        "email": "camille.chatgpt@exemple.fr", "iat": now, "exp": now + 300,
    });
    let key = STANDARD.decode(KEY).unwrap_or_default();
    encode(&header, &claims, &EncodingKey::from_ec_der(&key)).unwrap_or_default()
}

async fn revoke(State(store): State<Shared>, Form(form): Form<Params>) -> StatusCode {
    if let Some(token) = form.get("token") {
        open(&store).refresh.remove(token);
    }
    StatusCode::OK
}

fn authorized(store: &Shared, headers: &HeaderMap) -> bool {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok()?.strip_prefix("Bearer "))
        .is_some_and(|token| open(store).access.contains(token))
}

async fn models(State(store): State<Shared>, headers: HeaderMap) -> Response {
    if !authorized(&store, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    Json(json!({ "models": [
        { "slug": "interne", "display_name": "Interne", "visibility": "hide" },
        { "slug": "gpt-fictif", "display_name": "GPT fictif", "visibility": "list" },
        { "slug": "gpt-fictif-mini", "display_name": "GPT fictif mini", "visibility": "list" },
    ]}))
    .into_response()
}

async fn responses(
    State(store): State<Shared>,
    headers: HeaderMap,
    Json(request): Json<Value>,
) -> Response {
    if !authorized(&store, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let allowed = ["model", "instructions", "input", "store", "stream", "text"];
    let strict = request
        .as_object()
        .is_some_and(|body| body.keys().all(|key| allowed.contains(&key.as_str())));
    if !strict || request["store"] != json!(false) || request["stream"] != json!(true) {
        return refuse("unsupported_parameter");
    }
    let content = request["input"][0]["content"].as_str().unwrap_or_default();
    let events = if content.contains("forfait épuisé") {
        vec![json!({ "type": "response.failed", "response": { "error": {
            "code": "subscription_sharing_usage_limit_exceeded" } } })]
    } else {
        let input = serde_json::from_str(content).unwrap_or_default();
        let Some(answer) = crate::answer(request["text"]["format"]["name"].as_str(), &input) else {
            return refuse("invalid_request");
        };
        let text = answer.to_string();
        let middle = text.char_indices().nth(text.chars().count() / 2);
        let (start, end) = text.split_at(middle.map_or(0, |(at, _)| at));
        vec![
            json!({ "type": "response.created" }),
            json!({ "type": "response.output_text.delta", "delta": start }),
            json!({ "type": "response.output_text.delta", "delta": end }),
            json!({ "type": "response.completed", "response": { "usage": {
                "input_tokens": 900, "output_tokens": 300 } } }),
        ]
    };
    let body: String = events
        .iter()
        .map(|event| {
            let name = event["type"].as_str().unwrap_or_default();
            format!("event: {name}\ndata: {event}\n\n")
        })
        .collect();
    ([(header::CONTENT_TYPE, "text/event-stream")], body).into_response()
}
