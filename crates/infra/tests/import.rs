//! Import et matching, avec une vraie base et le service d'offres fictives.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeMap;

use enunclic_domain::{
    account::EmailAddress,
    criteria::{ContractType, Criteria, Location, PrivateCriteria, RemoteMode},
};
use enunclic_infra::{
    MIGRATOR,
    crypto::Keyring,
    france_travail::{FranceTravail, FranceTravailError, Search},
    import, matching,
    settings::FranceTravailSettings,
    store,
};
use fake_france_travail::Fake;
use sqlx::PgPool;
use uuid::Uuid;

fn keyring() -> Keyring {
    let key = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=";
    Keyring::new(&format!("test:{key}").into(), &key.to_owned().into()).unwrap()
}

async fn client(fake: &Fake) -> FranceTravail {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let router = fake.clone().router();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    FranceTravail::new(FranceTravailSettings {
        ft_client_id: Some("id".to_owned().into()),
        ft_client_secret: Some("secret".to_owned().into()),
        ft_token_url: format!("{base}/token"),
        ft_api_url: base,
    })
    .unwrap()
    .unwrap()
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
            lat: 45.758,
            lon: 4.835,
            radius_km: 100,
        }],
        paused: false,
        private: PrivateCriteria {
            min_salary_eur: Some(58_000),
            current_employer: Some("Tissages Fictifs SAS".into()),
            ..PrivateCriteria::default()
        },
    }
}

async fn user(pool: &PgPool, email: &str, criteria: &Criteria) -> Uuid {
    let email = EmailAddress::parse(email).unwrap();
    store::account::register(pool, &keyring(), &email, "hash", "CODE")
        .await
        .unwrap();
    let id = store::account::credentials(pool, &keyring(), &email)
        .await
        .unwrap()
        .unwrap()
        .user;
    assert!(
        store::account::verify_email(pool, id, "CODE")
            .await
            .unwrap()
    );
    store::sessions::open(pool, id).await.unwrap();
    replace(pool, id, criteria).await;
    id
}

async fn replace(pool: &PgPool, id: Uuid, criteria: &Criteria) {
    let key = store::user_key(pool, &keyring(), id)
        .await
        .unwrap()
        .unwrap();
    store::criteria::replace(pool, &key, id, criteria)
        .await
        .unwrap();
}

/// Programme et exécute un import, comme le ferait le worker.
async fn import(pool: &PgPool, client: &FranceTravail) {
    sqlx::query("DELETE FROM outbox")
        .execute(pool)
        .await
        .unwrap();
    assert!(import::schedule(pool, 0).await.unwrap());
    let run: Uuid =
        sqlx::query_scalar("SELECT subject_id FROM outbox WHERE kind = 'import_offers'")
            .fetch_one(pool)
            .await
            .unwrap();
    import::run(pool, client, run).await.unwrap();
}

/// Règle qui a écarté chaque offre, ou « gardée ».
async fn results(pool: &PgPool, id: Uuid) -> BTreeMap<String, String> {
    matching::run(pool, &keyring(), id).await.unwrap();
    let key = store::user_key(pool, &keyring(), id)
        .await
        .unwrap()
        .unwrap();
    matching::summaries(pool, &key, id)
        .await
        .unwrap()
        .into_iter()
        .map(|m| {
            let offer = m.url.rsplit('/').next().unwrap().to_owned();
            (offer, m.rejected_by.unwrap_or_else(|| "gardée".into()))
        })
        .collect()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn hard_rules_leave_only_compatible_offers(pool: PgPool) {
    let fake = Fake::default();
    let id = user(&pool, "camille@exemple.fr", &criteria()).await;
    import(&pool, &client(&fake).await).await;
    let results = results(&pool, id).await;
    let expected = [
        ("900FIC00", "gardée"),
        ("900FIC01", "company"), // employeur actuel
        ("900FIC02", "remote"),
        ("900FIC03", "sector"),
        ("900FIC04", "salary"),
        ("900FIC05", "contract"),
        ("900FIC06", "gardée"), // anonyme et sans salaire, donc à vérifier
        ("900FIC09", "contract"),
        ("900FIC15", "duplicate"),
    ];
    for (offer, result) in expected {
        assert_eq!(
            results.get(offer).map(String::as_str),
            Some(result),
            "{offer}"
        );
    }
    assert_eq!(results.len(), expected.len(), "{results:?}");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn new_criteria_replace_old_results(pool: PgPool) {
    let id = user(&pool, "camille@exemple.fr", &criteria()).await;
    import(&pool, &client(&Fake::default()).await).await;
    assert_eq!(results(&pool, id).await["900FIC04"], "salary");
    let mut lower = criteria();
    lower.private.min_salary_eur = Some(30_000);
    replace(&pool, id, &lower).await;
    let after = results(&pool, id).await;
    assert_eq!(after["900FIC04"], "gardée");
    assert_eq!(after.len(), 9);
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn offers_of_another_trade_are_rejected(pool: PgPool) {
    let id = user(&pool, "camille@exemple.fr", &criteria()).await;
    let rust = Criteria {
        job_titles: vec!["Développeur Rust".into()],
        ..Criteria::default()
    };
    let other = user(&pool, "sacha@exemple.fr", &rust).await;
    import(&pool, &client(&Fake::default()).await).await;
    assert_eq!(results(&pool, id).await["900FIC10"], "title");
    let results = results(&pool, other).await;
    assert_eq!(results["900FIC10"], "gardée");
    assert_eq!(results["900FIC00"], "title");
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn a_removed_offer_disappears(pool: PgPool) {
    let fake = Fake::default();
    let client = client(&fake).await;
    let id = user(&pool, "camille@exemple.fr", &criteria()).await;
    import(&pool, &client).await;
    let before = results(&pool, id).await.len();
    fake.remove("900FIC00");
    import(&pool, &client).await;
    let after = results(&pool, id).await;
    assert_eq!(after.len(), before - 1);
    assert!(!after.contains_key("900FIC00"));

    // Plus personne ne cherche ce métier : les offres encore en ligne ne sont pas effacées.
    replace(
        &pool,
        id,
        &Criteria {
            paused: true,
            ..criteria()
        },
    )
    .await;
    import(&pool, &client).await;
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM offers")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(usize::try_from(left).unwrap(), after.len());
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn an_unknown_place_does_not_block_the_import(pool: PgPool) {
    let id = user(&pool, "camille@exemple.fr", &criteria()).await;
    let mut lost = criteria();
    lost.locations[0].insee_code = "99999".into();
    user(&pool, "sacha@exemple.fr", &lost).await;
    import(&pool, &client(&Fake::default()).await).await;
    assert!(!results(&pool, id).await.is_empty());
    let code: Option<String> = sqlx::query_scalar("SELECT error_code FROM ingestion_runs")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(code.as_deref(), Some("searches_refused"));
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn imports_are_spaced(pool: PgPool) {
    assert!(import::schedule(&pool, 360).await.unwrap());
    assert!(!import::schedule(&pool, 360).await.unwrap());
    assert!(
        !import::schedule(&pool, 0).await.unwrap(),
        "une seule tâche en attente à la fois"
    );
}

#[tokio::test]
async fn an_unreachable_service_is_reported() {
    let client = FranceTravail::new(FranceTravailSettings {
        ft_client_id: Some("id".to_owned().into()),
        ft_client_secret: Some("secret".to_owned().into()),
        ft_token_url: "http://127.0.0.1:1/token".into(),
        ft_api_url: "http://127.0.0.1:1".into(),
    })
    .unwrap()
    .unwrap();
    let error = client
        .search(&Search {
            keywords: "x".into(),
            place: None,
        })
        .await
        .unwrap_err();
    assert!(matches!(error, FranceTravailError::Network));
}
