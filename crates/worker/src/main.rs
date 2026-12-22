//! Publie les tâches de la base vers Redis, les exécute et applique les durées de conservation.

use std::{sync::Arc, time::Duration};

use anyhow::Context;
use apalis::prelude::*;
use apalis_core::backend::Vacuum;
use apalis_redis::{Config, RedisStorage};
use enunclic_infra::{
    InfraError, applications,
    chatgpt::ChatGpt,
    crypto::Keyring,
    cv, export,
    france_travail::FranceTravail,
    import,
    llm::Llm,
    matching,
    outbox::{self, TaskKind},
    selection,
    settings::{
        self, ChatGptSettings, DatabaseSettings, FranceTravailSettings, KeySettings,
        MistralSettings, WorkerSettings,
    },
    store, telemetry,
};
use secrecy::ExposeSecret;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

/// Message placé dans Redis : des identifiants, jamais de donnée personnelle.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Job {
    outbox_id: Uuid,
    kind: String,
    subject_id: Uuid,
}

struct Shared {
    pool: PgPool,
    keyring: Keyring,
    france_travail: Option<FranceTravail>,
    llm: Llm,
}

const PUBLISH_EVERY: Duration = Duration::from_secs(1);
const CHECK_IMPORT_EVERY: Duration = Duration::from_secs(60);
const KEEP_ALIVE: Duration = Duration::from_secs(30);
const PURGE_EVERY: Duration = Duration::from_secs(3600);
const CONCURRENCY: usize = 4;
/// `apalis-redis` ne relit une file vide qu'à chaque signal de vie, toutes les 30 secondes par
/// défaut. C'est donc aussi le délai maximal avant le début d'une tâche.
const HEARTBEAT: Duration = Duration::from_secs(1);
/// Signaux manqués avant de considérer un worker comme mort et de reprendre ses tâches.
const MISSED_HEARTBEATS: usize = 60;
const RESTART_DELAY: Duration = Duration::from_secs(2);

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    telemetry::init();
    let database: DatabaseSettings = settings::load().context("configuration")?;
    let keys: KeySettings = settings::load().context("configuration")?;
    let worker: WorkerSettings = settings::load().context("configuration")?;

    let france_travail: FranceTravailSettings = settings::load().context("configuration")?;

    let mistral: MistralSettings = settings::load().context("configuration")?;
    let chatgpt: ChatGptSettings = settings::load().context("configuration")?;

    let context = Arc::new(Shared {
        pool: store::connect(&database.database_url, database.database_pool).await?,
        keyring: Keyring::new(&keys.master_keys, &keys.email_hash_key)?,
        france_travail: FranceTravail::new(france_travail)?,
        llm: Llm::new(mistral, ChatGpt::new(chatgpt)?)?,
    });
    let redis = apalis_redis::connect(worker.redis_url.expose_secret())
        .await
        .map_err(|_| anyhow::anyhow!("connexion à Redis impossible"))?;
    let config = Config::default()
        .queue("enunclic")
        .heartbeat_interval(HEARTBEAT)
        .missed_heartbeats(MISSED_HEARTBEATS)
        .persist_results(false);
    let storage: RedisStorage<Job> = RedisStorage::new(redis).with_config(config);

    tokio::spawn(publish_loop(context.pool.clone(), storage.clone()));
    tokio::spawn(purge_loop(context.pool.clone(), storage.clone()));

    if context.france_travail.is_some() {
        tokio::spawn(import_loop(
            context.pool.clone(),
            worker.import_every_minutes,
        ));
    } else {
        tracing::warn!("identifiants France Travail absents, import désactivé");
    }

    if context.llm.is_enabled() {
        let (every, hour) = (worker.selection_every_minutes, worker.selection_from_hour);
        tokio::spawn(selection_loop(context.pool.clone(), every, hour));
    } else {
        tracing::warn!("clé Mistral absente, traitements IA désactivés");
    }

    tracing::info!("worker prêt");
    // Une coupure de Redis arrête apalis : on le relance jusqu'à la demande d'arrêt.
    loop {
        let run = WorkerBuilder::new(format!("enunclic-{}", Uuid::now_v7()))
            .backend(storage.clone())
            .concurrency(CONCURRENCY)
            .data(context.clone())
            .build(run_job)
            .run_until(shutdown());
        match run.await {
            Ok(()) => return Ok(()),
            Err(error) => tracing::error!(%error, "file de tâches interrompue, relance prévue"),
        }
        tokio::select! {
            () = tokio::time::sleep(RESTART_DELAY) => (),
            _ = shutdown() => return Ok(()),
        }
    }
}

async fn run_job(job: Job, context: Data<Arc<Shared>>) -> Result<(), BoxDynError> {
    let work = execute(&job, &context);
    tokio::pin!(work);
    let mut alive = tokio::time::interval(KEEP_ALIVE);
    let result = loop {
        tokio::select! {
            result = &mut work => break result,
            // Sans ce signal, une tâche de plus de deux minutes serait publiée une seconde fois.
            _ = alive.tick() => outbox::touch(&context.pool, job.outbox_id).await?,
        }
    };
    match result {
        Ok(()) => {
            outbox::complete(&context.pool, job.outbox_id).await?;
            tracing::info!(kind = job.kind, "tâche terminée");
            Ok(())
        }
        Err(error) => {
            // La ligne reste en base : la tâche sera republiée.
            tracing::warn!(kind = job.kind, %error, "échec, nouvel essai prévu");
            Err(error.into())
        }
    }
}

async fn execute(job: &Job, context: &Shared) -> Result<(), InfraError> {
    match TaskKind::parse(&job.kind) {
        Some(TaskKind::ExportAccount) => {
            export::build(&context.pool, &context.keyring, job.subject_id).await
        }
        Some(TaskKind::MatchOffers) => {
            matching::run(&context.pool, &context.keyring, job.subject_id).await
        }
        Some(TaskKind::ImportOffers) => match &context.france_travail {
            Some(client) => import::run(&context.pool, client, job.subject_id).await,
            None => import::mark_failed(&context.pool, job.subject_id).await,
        },
        Some(TaskKind::ParseCv) => {
            cv::run(
                &context.pool,
                &context.keyring,
                &context.llm,
                job.subject_id,
            )
            .await
        }
        Some(TaskKind::BuildSelection) => {
            selection::run(
                &context.pool,
                &context.keyring,
                &context.llm,
                job.subject_id,
            )
            .await
        }
        Some(TaskKind::GenerateApplication) => {
            applications::generate(
                &context.pool,
                &context.keyring,
                &context.llm,
                job.subject_id,
            )
            .await
        }
        None => {
            tracing::error!(kind = job.kind, "type de tâche inconnu, abandonné");
            Ok(())
        }
    }
}

async fn selection_loop(pool: PgPool, every_minutes: u32, from_hour: u8) {
    let every = Duration::from_secs(60) * every_minutes.max(1);
    let mut tick = tokio::time::interval(every);
    loop {
        tick.tick().await;
        match selection::schedule(&pool, from_hour).await {
            Ok(0) => {}
            Ok(accounts) => tracing::info!(accounts, "sélections du jour programmées"),
            Err(error) => tracing::error!(%error, "sélections non programmées"),
        }
    }
}

async fn import_loop(pool: PgPool, every_minutes: u32) {
    let mut tick = tokio::time::interval(CHECK_IMPORT_EVERY);
    loop {
        tick.tick().await;
        match import::schedule(&pool, every_minutes).await {
            Ok(true) => tracing::info!("import des offres programmé"),
            Ok(false) => {}
            Err(error) => tracing::error!(%error, "import non programmé"),
        }
    }
}

async fn publish_loop(pool: PgPool, mut storage: RedisStorage<Job>) {
    let mut tick = tokio::time::interval(PUBLISH_EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        if let Err(error) = publish(&pool, &mut storage).await {
            tracing::error!(%error, "publication des tâches impossible");
        }
    }
}

async fn publish(pool: &PgPool, storage: &mut RedisStorage<Job>) -> Result<(), InfraError> {
    for task in outbox::take_abandoned(pool).await? {
        tracing::error!(
            kind = task.kind,
            "tâche abandonnée après une heure d'échecs"
        );
        match TaskKind::parse(&task.kind) {
            Some(TaskKind::ExportAccount) => export::mark_failed(pool, task.subject_id).await?,
            Some(TaskKind::ImportOffers) => import::mark_failed(pool, task.subject_id).await?,
            Some(TaskKind::ParseCv) => cv::mark_failed(pool, task.subject_id, "ai_failed").await?,
            Some(TaskKind::GenerateApplication) => {
                applications::mark_failed(pool, task.subject_id, "ai_failed").await?;
            }
            // Ces deux tâches sont reprogrammées d'elles-mêmes.
            Some(TaskKind::MatchOffers | TaskKind::BuildSelection) | None => {}
        }
    }
    for task in outbox::claim(pool, 50).await? {
        let job = Job {
            outbox_id: task.id,
            kind: task.kind,
            subject_id: task.subject_id,
        };
        if storage.push(job).await.is_err() {
            tracing::warn!("Redis indisponible, tâche conservée en base");
            outbox::release(pool, task.id).await?;
        }
    }
    Ok(())
}

async fn purge_loop(pool: PgPool, mut storage: RedisStorage<Job>) {
    let mut tick = tokio::time::interval(PURGE_EVERY);
    loop {
        tick.tick().await;
        match store::account::purge_expired(&pool).await {
            Ok(purged) => tracing::info!(
                tokens = purged.tokens,
                codes = purged.codes,
                exports = purged.exports,
                accounts = purged.accounts,
                offers = purged.offers,
                history = purged.history,
                "données expirées supprimées"
            ),
            Err(error) => tracing::error!(%error, "nettoyage impossible"),
        }
        // Sans cela, Redis garderait pour toujours la trace des tâches terminées.
        if storage.vacuum().await.is_err() {
            tracing::warn!("nettoyage de Redis impossible");
        }
    }
}

async fn shutdown() -> Result<(), std::io::Error> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut terminate = signal(SignalKind::terminate())?;
    tokio::select! {
        result = tokio::signal::ctrl_c() => result,
        _ = terminate.recv() => Ok(()),
    }
}
