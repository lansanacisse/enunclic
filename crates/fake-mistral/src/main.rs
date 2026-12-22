#[tokio::main]
async fn main() -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", 8091)).await?;
    println!("Modèle fictif sur le port 8091");
    axum::serve(
        listener,
        fake_mistral::router().merge(fake_mistral::openai::router()),
    )
    .await
}
