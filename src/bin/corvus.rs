use tracing_subscriber::EnvFilter;
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
    let config = corvus::config::Config::from_env()?;
    let fixture = std::env::var("CORVUS_PROFILE").unwrap_or_else(|_| "fixture".into()) == "fixture";
    let service = corvus::services::multi::service(config, fixture);
    tonic::transport::Server::builder()
        .serve_with_shutdown("127.0.0.1:50051".parse()?, service, async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
