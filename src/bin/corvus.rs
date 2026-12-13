use std::sync::Arc;

use corvus::{
    adapter::Adapter, blackbaud::session::FixtureUpstream, config::Config, services::router,
};

use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let config = Config::from_env()?;
    if std::env::var("CORVUS_PROFILE").is_ok_and(|profile| profile != "fixture") {
        anyhow::bail!("The selected profile requires an authorized live upstream");
    }
    let upstream = FixtureUpstream::from_json(include_str!("../../fixtures/context.json"))?;

    let adapter = Adapter::new(config, Arc::new(upstream))?;

    let address = "127.0.0.1:50051".parse()?;

    tracing::info!(
        %address,
        version = env!("CARGO_PKG_VERSION"),
        "Corvus listening in fixture mode"
    );

    router(adapter)?
        .serve_with_shutdown(address, async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;

    Ok(())
}
