use anyhow::{Context, bail};
use enunclic_infra::{
    MIGRATOR,
    chatgpt::ChatGpt,
    crypto::Keyring,
    mail::Mailer,
    settings::{self, ApiSettings, ChatGptSettings, DatabaseSettings, KeySettings},
    store, telemetry,
};
use tokio::{net::TcpListener, signal};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("openapi") => {
            println!("{}", enunclic_api::openapi().to_pretty_json()?);
            Ok(())
        }
        Some("migrate") => {
            telemetry::init();
            let database: DatabaseSettings = settings::load().context("configuration")?;
            let pool = store::connect(&database.database_url, 1).await?;
            MIGRATOR.run(&pool).await.context("migrations")?;
            tracing::info!("migrations appliquées");
            Ok(())
        }
        None | Some("serve") => serve().await,
        Some(_) => bail!("commande inconnue, attendu : serve, migrate ou openapi"),
    }
}

async fn serve() -> anyhow::Result<()> {
    telemetry::init();
    let database: DatabaseSettings = settings::load().context("configuration")?;
    let keys: KeySettings = settings::load().context("configuration")?;
    let api: ApiSettings = settings::load().context("configuration")?;
    let chatgpt: ChatGptSettings = settings::load().context("configuration")?;

    let pool = store::connect(&database.database_url, database.database_pool).await?;
    let keyring = Keyring::new(&keys.master_keys, &keys.email_hash_key)?;
    let mailer = Mailer::smtp(&api.smtp_url, &api.mail_from)?;
    let app = enunclic_api::build(pool, keyring, mailer, ChatGpt::new(chatgpt)?, &api)?;

    let listener = TcpListener::bind(api.http_addr)
        .await
        .context("ouverture du port")?;
    tracing::info!(addr = %api.http_addr, "API prête");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown())
    .await
    .context("serveur HTTP")
}

async fn shutdown() {
    let interrupt = async { signal::ctrl_c().await.ok() };
    #[cfg(unix)]
    let terminate = async {
        match signal::unix::signal(signal::unix::SignalKind::terminate()) {
            Ok(mut stream) => stream.recv().await,
            Err(_) => std::future::pending().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<Option<()>>();
    tokio::select! { _ = interrupt => (), _ = terminate => () }
    tracing::info!("arrêt demandé");
}
