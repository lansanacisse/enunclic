//! CV, sélection et candidatures, avec une vraie base, un modèle fictif et des offres fictives.
#![allow(clippy::unwrap_used, clippy::panic)]

use enunclic_domain::{
    account::EmailAddress,
    application::ApplicationStatus,
    consent::ConsentPurpose,
    criteria::{Criteria, PrivateCriteria},
    fact_check::FindingKind,
    profile::{FactContent, Identity},
};
use enunclic_infra::{
    MIGRATOR,
    applications::{self, Refusal},
    crypto::{Keyring, UserKey},
    cv,
    france_travail::FranceTravail,
    import,
    llm::Llm,
    matching, selection,
    settings::{FranceTravailSettings, MistralSettings},
    store::{self, facts::FactChange},
};
use fake_france_travail::Fake;
use sqlx::PgPool;
use uuid::Uuid;

const CV: &[u8] = include_bytes!("fixtures/cv-fictif.pdf");
const SCANNED: &[u8] = include_bytes!("fixtures/cv-scanne.pdf");

fn keyring() -> Keyring {
    let key = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=";
    Keyring::new(&format!("test:{key}").into(), &key.to_owned().into()).unwrap()
}

async fn serve(router: axum::Router) -> String {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    base
}

async fn llm() -> Llm {
    Llm::new(MistralSettings {
        mistral_api_key: Some("fictif".to_owned().into()),
        mistral_api_url: serve(fake_mistral::router()).await,
        mistral_fast_model: "fictif".into(),
        mistral_writing_model: "fictif".into(),
    })
    .unwrap()
}

struct Candidate {
    id: Uuid,
    key: UserKey,
}

async fn consent(pool: &PgPool, user: Uuid, granted: bool) {
    let purpose = ConsentPurpose::AiProcessing;
    store::consents::record(pool, user, purpose, granted, purpose.current_text_version())
        .await
        .unwrap();
}

async fn candidate(pool: &PgPool) -> Candidate {
    let email = EmailAddress::parse("camille@exemple.fr").unwrap();
    store::account::register(pool, &keyring(), &email, "hash", "CODE")
        .await
        .unwrap();
    let id = store::account::credentials(pool, &keyring(), &email)
        .await
        .unwrap()
        .unwrap()
        .user;
    store::account::verify_email(pool, id, "CODE")
        .await
        .unwrap();
    store::sessions::open(pool, id).await.unwrap();
    consent(pool, id, true).await;
    let key = store::user_key(pool, &keyring(), id)
        .await
        .unwrap()
        .unwrap();
    let identity = Identity {
        first_name: Some("Camille".into()),
        last_name: Some("Exemple".into()),
        ..Identity::default()
    };
    store::profile::update_identity(pool, &key, id, |_| Ok::<_, ()>(identity))
        .await
        .unwrap()
        .unwrap();
    let criteria = Criteria {
        job_titles: vec!["Contrôleur de gestion".into()],
        private: PrivateCriteria {
            current_employer: Some("Tissages Fictifs".into()),
            ..PrivateCriteria::default()
        },
        ..Criteria::default()
    };
    store::criteria::replace(pool, &key, id, &criteria)
        .await
        .unwrap();
    Candidate { id, key }
}

async fn import_cv(pool: &PgPool, candidate: &Candidate, llm: &Llm, pdf: &[u8]) -> cv::ImportState {
    let import = cv::request(pool, &candidate.key, candidate.id, pdf)
        .await
        .unwrap();
    cv::run(pool, &keyring(), llm, import).await.unwrap();
    cv::state(pool, &candidate.key, candidate.id, import)
        .await
        .unwrap()
        .unwrap()
}

async fn confirm_all(pool: &PgPool, candidate: &Candidate) {
    for fact in store::facts::list(pool, &candidate.key, candidate.id)
        .await
        .unwrap()
    {
        let change = FactChange {
            position: None,
            content: None,
            confirm: true,
        };
        store::facts::change(pool, &candidate.key, candidate.id, fact.id, change)
            .await
            .unwrap();
    }
}

async fn import_offers(pool: &PgPool, user: Uuid) {
    let base = serve(Fake::default().router()).await;
    let client = FranceTravail::new(FranceTravailSettings {
        ft_client_id: Some("id".to_owned().into()),
        ft_client_secret: Some("secret".to_owned().into()),
        ft_token_url: format!("{base}/token"),
        ft_api_url: base,
    })
    .unwrap()
    .unwrap();
    assert!(import::schedule(pool, 0).await.unwrap());
    let run: Uuid =
        sqlx::query_scalar("SELECT subject_id FROM outbox WHERE kind = 'import_offers'")
            .fetch_one(pool)
            .await
            .unwrap();
    import::run(pool, &client, run).await.unwrap();
    matching::run(pool, &keyring(), user).await.unwrap();
}

async fn count(pool: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_cv_becomes_facts_to_confirm(pool: PgPool) {
    let camille = candidate(&pool).await;
    let llm = llm().await;
    let state = import_cv(&pool, &camille, &llm, CV).await;
    assert_eq!((state.status.as_str(), state.error_code), ("done", None));

    let texts: Vec<String> = state
        .to_confirm
        .iter()
        .map(|fact| fact.content.text())
        .collect();
    let has = |text: &str| texts.iter().any(|t| t.contains(text));
    assert!(has("Tissages Fictifs") && has("Encadrement d'une équipe de 8 personnes"));
    assert!(has("Master contrôle de gestion") && has("Power BI") && has("Anglais"));
    assert!(
        !has("Python") && !has("Banque Fictive"),
        "inventions du modèle : {texts:?}"
    );
    assert_eq!(state.to_confirm.len(), 8);
    let experience = state
        .to_confirm
        .iter()
        .find(|f| matches!(&f.content, FactContent::Experience { company, .. } if company == "Tissages Fictifs"))
        .unwrap();
    assert_eq!(
        state
            .to_confirm
            .iter()
            .filter(|f| f.parent_id == Some(experience.id))
            .count(),
        2
    );

    // Un second import ne duplique pas ce qui est confirmé, et remplace l'ancien fichier.
    confirm_all(&pool, &camille).await;
    assert!(
        import_cv(&pool, &camille, &llm, CV)
            .await
            .to_confirm
            .is_empty()
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM profile_facts").await, 8);
    assert_eq!(count(&pool, "SELECT count(*) FROM cv_imports").await, 1);
    let pdf = cv::current_pdf(&pool, &camille.key, camille.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(pdf.as_slice(), CV);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_unusable_cv_explains_why(pool: PgPool) {
    let camille = candidate(&pool).await;
    let llm = llm().await;
    let error = |state: cv::ImportState| state.error_code.unwrap();
    assert_eq!(
        error(import_cv(&pool, &camille, &llm, SCANNED).await),
        "no_text_in_pdf"
    );
    assert_eq!(
        error(import_cv(&pool, &camille, &llm, b"%PDF-1.4 abime").await),
        "unreadable_pdf"
    );
    consent(&pool, camille.id, false).await;
    assert_eq!(
        error(import_cv(&pool, &camille, &llm, CV).await),
        "consent_required"
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM llm_usage").await, 0);
    let kept = count(
        &pool,
        "SELECT count(*) FROM cv_imports WHERE pdf_enc IS NOT NULL",
    )
    .await;
    assert_eq!(kept, 0, "un fichier inutilisable n'est pas conservé");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn the_day_has_five_offers_at_most_and_no_repeat(pool: PgPool) {
    let camille = candidate(&pool).await;
    let llm = llm().await;
    import_offers(&pool, camille.id).await;
    assert_eq!(
        selection::schedule(&pool, 0).await.unwrap(),
        0,
        "aucun fait confirmé"
    );
    import_cv(&pool, &camille, &llm, CV).await;
    confirm_all(&pool, &camille).await;
    assert_eq!(selection::schedule(&pool, 0).await.unwrap(), 1);
    assert_eq!(selection::schedule(&pool, 24).await.unwrap(), 0, "trop tôt");

    selection::run(&pool, &keyring(), &llm, camille.id)
        .await
        .unwrap();
    let today = async || {
        selection::today(&pool, &camille.key, camille.id)
            .await
            .unwrap()
            .1
            .unwrap()
    };
    let offers = today().await;
    assert_eq!(offers.len(), 5);
    for offer in &offers {
        assert!(
            offer.title.contains("gestion") && offer.score == 84,
            "{}",
            offer.title
        );
        // Les « 25 ans d'expérience » inventés par le modèle ne sont pas montrés.
        assert_eq!(offer.reasons.reasons.len(), 2);
    }
    assert!(
        selection::decide(&pool, camille.id, 1, false)
            .await
            .unwrap()
    );
    assert!(!selection::decide(&pool, camille.id, 6, true).await.unwrap());
    assert_eq!(today().await[0].decision, "rejected");

    // Le lendemain, seules des offres jamais vues sont proposées, sans nouvel appel au modèle.
    let calls = count(&pool, "SELECT count(*) FROM llm_usage").await;
    sqlx::query("UPDATE daily_selections SET selection_date = selection_date - 1")
        .execute(&pool)
        .await
        .unwrap();
    selection::run(&pool, &keyring(), &llm, camille.id)
        .await
        .unwrap();
    let seen: Vec<Uuid> = offers.iter().map(|offer| offer.offer_id).collect();
    if let Some(next) = selection::today(&pool, &camille.key, camille.id)
        .await
        .unwrap()
        .1
    {
        assert!(next.iter().all(|offer| !seen.contains(&offer.offer_id)));
    }
    assert_eq!(count(&pool, "SELECT count(*) FROM llm_usage").await, calls);
}

async fn ready(pool: &PgPool, llm: &Llm) -> (Candidate, Uuid) {
    let camille = candidate(pool).await;
    import_cv(pool, &camille, llm, CV).await;
    confirm_all(pool, &camille).await;
    import_offers(pool, camille.id).await;
    let offer: Uuid =
        sqlx::query_scalar("SELECT id FROM offers WHERE source_offer_id = '900FIC00'")
            .fetch_one(pool)
            .await
            .unwrap();
    (camille, offer)
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_application_goes_from_draft_to_sent(pool: PgPool) {
    let llm = llm().await;
    let (camille, offer) = ready(&pool, &llm).await;
    let (key, user) = (&camille.key, camille.id);
    let questions = [
        "Quel est votre préavis ?".to_owned(),
        "Votre parcours ?".to_owned(),
    ];
    let id = applications::request(&pool, key, user, offer, &questions)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        applications::request(&pool, key, user, offer, &[])
            .await
            .unwrap(),
        Ok(id)
    );
    applications::generate(&pool, &keyring(), &llm, id)
        .await
        .unwrap();

    let detail = applications::detail(&pool, key, user, id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(detail.summary.status, "to_review");
    let first = &detail.versions[0];
    assert!(first.findings.is_empty(), "la seconde version est corrigée");
    assert!(
        first.letter.contains("Mécanique du Rhône") && first.letter.ends_with("Camille Exemple")
    );
    assert!(!first.letter.contains("SAP") && !first.letter.contains('['));
    assert_eq!(
        first.answers[0].answer, None,
        "un préavis inconnu ne s'invente pas"
    );
    assert!(first.answers[1].answer.is_some());

    // Rien à remplir ni à envoyer avant l'approbation.
    assert!(matches!(
        applications::fill(&pool, key, user, id).await.unwrap(),
        Err(Refusal::WrongStatus)
    ));
    assert_eq!(
        applications::mark_sent(&pool, user, id).await.unwrap(),
        Err(Refusal::WrongStatus)
    );

    let answers = vec![Some("Trois mois".to_owned()), None];
    let edited = applications::edit(&pool, key, user, id, "Ma lettre".into(), answers)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        applications::approve(&pool, key, user, id, edited, false)
            .await
            .unwrap(),
        Ok(())
    );
    let fill = applications::fill(&pool, key, user, id)
        .await
        .unwrap()
        .ok()
        .unwrap();
    assert_eq!((fill.version, fill.letter.as_str()), (edited, "Ma lettre"));
    assert_eq!(fill.answers[0].answer.as_deref(), Some("Trois mois"));

    // Une retouche annule l'approbation.
    applications::edit(
        &pool,
        key,
        user,
        id,
        "Autre lettre".into(),
        vec![None, None],
    )
    .await
    .unwrap()
    .unwrap();
    assert!(
        applications::fill(&pool, key, user, id)
            .await
            .unwrap()
            .is_err()
    );
    assert_eq!(
        applications::approve(&pool, key, user, id, edited, false)
            .await
            .unwrap(),
        Ok(())
    );
    assert_eq!(
        applications::mark_sent(&pool, user, id).await.unwrap(),
        Ok(())
    );
    assert_eq!(
        applications::mark_sent(&pool, user, id).await.unwrap(),
        Ok(())
    );
    let edit = applications::edit(&pool, key, user, id, "x".into(), vec![None, None])
        .await
        .unwrap();
    assert_eq!(
        edit,
        Err(Refusal::WrongStatus),
        "une lettre envoyée ne change plus"
    );
    let next = ApplicationStatus::Interview;
    assert_eq!(
        applications::change_status(&pool, user, id, next)
            .await
            .unwrap(),
        Ok(())
    );

    // L'offre retirée, le suivi reste lisible.
    sqlx::query("DELETE FROM offers")
        .execute(&pool)
        .await
        .unwrap();
    let detail = applications::detail(&pool, key, user, id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        detail.summary.offer.company.as_deref(),
        Some("Mécanique du Rhône")
    );
    let history: Vec<&str> = detail
        .history
        .iter()
        .map(|e| e.to_status.as_str())
        .collect();
    assert_eq!(
        history,
        [
            "preparing",
            "to_review",
            "approved",
            "to_review",
            "approved",
            "sent",
            "interview"
        ]
    );
    assert_eq!(detail.versions.len(), 3);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn remaining_inventions_must_be_confirmed(pool: PgPool) {
    let llm = llm().await;
    let (camille, offer) = ready(&pool, &llm).await;
    let (key, user) = (&camille.key, camille.id);
    let questions = ["Question incorrigible".to_owned()];
    let id = applications::request(&pool, key, user, offer, &questions)
        .await
        .unwrap()
        .unwrap();
    applications::generate(&pool, &keyring(), &llm, id)
        .await
        .unwrap();
    let detail = applications::detail(&pool, key, user, id)
        .await
        .unwrap()
        .unwrap();
    let version = &detail.versions[0];
    let found: Vec<_> = version
        .findings
        .iter()
        .map(|f| (f.kind, f.excerpt.as_str()))
        .collect();
    assert_eq!(
        found,
        [(FindingKind::Number, "25"), (FindingKind::Name, "SAP")]
    );
    let approve = async |confirm| {
        applications::approve(&pool, key, user, id, version.id, confirm)
            .await
            .unwrap()
    };
    assert_eq!(approve(false).await, Err(Refusal::FindingsNotConfirmed));
    assert_eq!(approve(true).await, Ok(()));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_failed_draft_can_be_asked_again(pool: PgPool) {
    let llm = llm().await;
    let (camille, offer) = ready(&pool, &llm).await;
    let (key, user) = (&camille.key, camille.id);
    let id = applications::request(&pool, key, user, offer, &[])
        .await
        .unwrap()
        .unwrap();
    consent(&pool, user, false).await;
    applications::generate(&pool, &keyring(), &llm, id)
        .await
        .unwrap();
    let summary = || async {
        applications::list(&pool, key, user)
            .await
            .unwrap()
            .remove(0)
    };
    assert_eq!(
        summary().await.error_code.as_deref(),
        Some("consent_required")
    );

    consent(&pool, user, true).await;
    sqlx::query("DELETE FROM outbox")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        applications::request(&pool, key, user, offer, &[])
            .await
            .unwrap(),
        Ok(id)
    );
    applications::generate(&pool, &keyring(), &llm, id)
        .await
        .unwrap();
    assert_eq!(summary().await.status, "to_review");
}

/// Relève tout ce qui part vers le modèle, et vérifie que rien n'y désigne la candidate.
#[sqlx::test(migrator = "MIGRATOR")]
async fn nothing_sent_to_the_model_names_the_candidate(pool: PgPool) {
    use axum::{body::Bytes, routing::post};
    use std::sync::{Arc, Mutex};

    let real = serve(fake_mistral::router()).await;
    let sent: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = sent.clone();
    let spy = axum::Router::new().route(
        "/v1/chat/completions",
        post(move |body: Bytes| {
            log.lock()
                .unwrap()
                .push(String::from_utf8(body.to_vec()).unwrap());
            let url = format!("{real}/v1/chat/completions");
            async move {
                let request = reqwest::Client::new()
                    .post(url)
                    .header("content-type", "application/json");
                request
                    .body(body.to_vec())
                    .send()
                    .await
                    .unwrap()
                    .text()
                    .await
                    .unwrap()
            }
        }),
    );
    let llm = Llm::new(MistralSettings {
        mistral_api_key: Some("fictif".to_owned().into()),
        mistral_api_url: serve(spy).await,
        mistral_fast_model: "fictif".into(),
        mistral_writing_model: "fictif".into(),
    })
    .unwrap();
    let (camille, offer) = ready(&pool, &llm).await;
    selection::run(&pool, &keyring(), &llm, camille.id)
        .await
        .unwrap();
    let id = applications::request(&pool, &camille.key, camille.id, offer, &[])
        .await
        .unwrap()
        .unwrap();
    applications::generate(&pool, &keyring(), &llm, id)
        .await
        .unwrap();

    let sent = sent.lock().unwrap().join("\n").to_lowercase();
    assert!(sent.contains("[employeur]") && sent.contains("[prenom] [nom]"));
    for private in [
        "camille",
        "tissages fictifs",
        "06 12 34 56 78",
        "@exemple.fr",
    ] {
        assert!(!sent.contains(private), "{private} a été transmis");
    }
}
