#[tokio::main]
async fn main() -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", 8090)).await?;
    println!("Offres fictives sur le port 8090");
    axum::serve(listener, fake_france_travail::Fake::default().router()).await
}
