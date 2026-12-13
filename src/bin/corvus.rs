use std::sync::Arc;

use corvus::{
    adapter::Adapter,
    blackbaud::{client::BlackbaudClient, school_web::SchoolWebUpstream, session::FixtureUpstream},
    config::Config,
    services::{authenticated_router, router},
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
    let profile = std::env::var("CORVUS_PROFILE").unwrap_or_else(|_| "fixture".into());
    let server = match profile.as_str() {
        "fixture" => {
            let upstream = FixtureUpstream::from_json(include_str!("../../fixtures/context.json"))?;
            router(Adapter::new(config, Arc::new(upstream))?)?
        }
        "hunter" | "hunterschools" => {
            let session = std::env::var("CORVUS_HUNTER_SESSION")
                .map_err(|_| anyhow::anyhow!("Hunter requires CORVUS_HUNTER_SESSION"))?;
            let grpc_token = std::env::var("CORVUS_GRPC_TOKEN")
                .map_err(|_| anyhow::anyhow!("Hunter requires CORVUS_GRPC_TOKEN"))?;
            let client = BlackbaudClient::hunter_session(session.into())?;
            let adapter = Adapter::new(config, Arc::new(SchoolWebUpstream::new(client)))?;
            authenticated_router(adapter, grpc_token.into())?
        }
        _ => anyhow::bail!("The selected profile requires an authorized live upstream"),
    };

    let address = "127.0.0.1:50051".parse()?;
    tracing::info!(%address, %profile, "Corvus listening");

    server
        .serve_with_shutdown(address, async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;

    Ok(())
}
