//! Imite l'API de Mistral, pour le développement et les tests. Aucun modèle derrière : les réponses
//! sont fixes, avec des erreurs volontaires qu'Enunclic doit repérer. `openai` imite la connexion à
//! un compte ChatGPT.

pub mod openai;

use axum::{
    Json, Router,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use serde_json::{Value, json};

pub fn router() -> Router {
    Router::new().route("/v1/chat/completions", post(complete))
}

async fn complete(Json(request): Json<Value>) -> Response {
    let input = request["messages"][1]["content"]
        .as_str()
        .and_then(|content| serde_json::from_str::<Value>(content).ok())
        .unwrap_or_default();
    let task = request["response_format"]["json_schema"]["name"].as_str();
    let Some(answer) = answer(task, &input) else {
        return StatusCode::UNPROCESSABLE_ENTITY.into_response();
    };
    Json(json!({
        "id": "fictif",
        "object": "chat.completion",
        "model": request["model"],
        "choices": [{
            "index": 0,
            "message": { "role": "assistant", "content": answer.to_string() },
            "finish_reason": "stop",
        }],
        "usage": { "prompt_tokens": 900, "completion_tokens": 300, "total_tokens": 1200 },
    }))
    .into_response()
}

fn answer(task: Option<&str>, input: &Value) -> Option<Value> {
    Some(match task? {
        "parse_cv" => cv(),
        "score_offer" => score(input),
        "write_application" => letter(input),
        "answer_questions" => json!({ "answers": answers(input) }),
        _ => return None,
    })
}

/// Correspond au CV fictif des tests, avec deux inventions : Python et la Banque Fictive.
fn cv() -> Value {
    json!({
        "experiences": [
            { "title": "Contrôleuse de gestion", "company": "Tissages Fictifs", "location": "Lyon",
              "start": "2019-03", "end": null,
              "achievements": ["Encadrement d'une équipe de 8 personnes", "Clôture mensuelle réduite de 10 à 5 jours"] },
            { "title": "Assistante contrôle de gestion", "company": "Fonderie Imaginaire", "location": "Grenoble",
              "start": "2015", "end": "2019", "achievements": [] },
            { "title": "Analyste", "company": "Banque Fictive", "location": null,
              "start": "2014", "end": "2015", "achievements": [] },
        ],
        "education": [{ "degree": "Master contrôle de gestion", "school": "Université Imaginaire", "year": 2014 }],
        "skills": ["Excel", "Power BI", "Python"],
        "languages": [{ "name": "Anglais", "level": "C1" }],
        "certifications": [],
    })
}

fn score(input: &Value) -> Value {
    let title = input["offer"]["title"]
        .as_str()
        .unwrap_or_default()
        .to_lowercase();
    json!({
        "score": if title.contains("gestion") { 84 } else { 35 },
        "reasons": [
            { "kind": "match", "text": "Votre expérience du contrôle de gestion correspond au poste." },
            { "kind": "match", "text": "Vos 25 ans d'expérience sont un atout." },
            { "kind": "gap", "text": "Le secteur de l'offre n'apparaît pas dans votre parcours." },
        ],
    })
}

/// La première version invente une durée et un outil. La seconde se corrige, sauf si une question
/// contient « incorrigible ».
fn letter(input: &Value) -> Value {
    let empty = Vec::new();
    let questions = input["questions"].as_array().unwrap_or(&empty);
    let stubborn = questions.iter().any(|q| {
        q["question"]
            .as_str()
            .is_some_and(|q| q.contains("incorrigible"))
    });
    let first = input["corrections"].as_array().is_none_or(Vec::is_empty);
    let company = input["offer"]["company"]
        .as_str()
        .unwrap_or("votre entreprise");
    let mut paragraphs = vec![
        json!({ "text": "Madame, Monsieur,", "fact_ids": [] }),
        json!({ "text": format!("Le poste que propose {company} correspond à mon parcours en contrôle de gestion."), "fact_ids": ["F1"] }),
    ];
    if first || stubborn {
        paragraphs.push(
            json!({ "text": "Forte de 25 ans d'expérience, je maîtrise SAP.", "fact_ids": ["F1"] }),
        );
    }
    paragraphs.push(json!({ "text": "Je serais heureuse d'échanger avec vous. Je vous prie d'agréer, Madame, Monsieur, mes salutations distinguées.", "fact_ids": [] }));
    if let Some(instruction) = input["instruction"].as_str() {
        // Suit la consigne à la lettre, pour vérifier qu'une invention demandée est signalée aussi.
        paragraphs.insert(
            1,
            json!({ "text": format!("Nouvelle version. {instruction}"), "fact_ids": [] }),
        );
    }
    json!({ "paragraphs": paragraphs, "answers": answers(input) })
}

/// Ne sait rien des outils. Pour une question « hors liste », invente un choix que le formulaire n'a pas.
fn answers(input: &Value) -> Vec<Value> {
    let empty = Vec::new();
    input["questions"]
        .as_array()
        .unwrap_or(&empty)
        .iter()
        .map(|item| {
            let question = item["question"].as_str().unwrap_or_default();
            let answer = if question.contains("ERP") {
                Value::Null
            } else if question.contains("hors liste") {
                json!("Peut-être")
            } else if let Some(first) = item["options"].get(0) {
                first.clone()
            } else {
                json!("Mon parcours en contrôle de gestion.")
            };
            json!({ "answer": answer, "fact_ids": [] })
        })
        .collect()
}
