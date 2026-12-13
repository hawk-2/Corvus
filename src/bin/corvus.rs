use std::sync::Arc;

use corvus::{
    adapter::Adapter,
    blackbaud::session::FixtureUpstream,
    config::Config,
    services::{academic::AcademicRpc, provider::ProviderRpc},
};

use lmspec::{
    academic::v1::academic_service_server::AcademicServiceServer,
    provider::v1::provider_service_server::ProviderServiceServer,
};

use tonic::transport::Server;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let config = Config::new(
        "corvus-fixture",
        "https://example.invalid",
        "America/New_York",
    )?;

    let upstream = FixtureUpstream::from_json(include_str!("../../fixtures/context.json"))?;

    let adapter = Adapter::new(config, Arc::new(upstream))?;

    let reflection = tonic_reflection::server::Builder::configure()
        .register_encoded_file_descriptor_set(lmspec::FILE_DESCRIPTOR_SET)
        .with_service_name("lmspec.provider.v1.ProviderService")
        .with_service_name("lmspec.academic.v1.AcademicService")
        .build_v1()?;

    let address = "127.0.0.1:50051".parse()?;

    tracing::info!(
        %address,
        version = env!("CARGO_PKG_VERSION"),
        "Corvus listening in fixture mode"
    );

    Server::builder()
        .add_service(reflection)
        .add_service(ProviderServiceServer::new(ProviderRpc::new(
            adapter.clone(),
        )))
        .add_service(AcademicServiceServer::new(AcademicRpc::new(adapter)))
        .serve_with_shutdown(address, async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;

    Ok(())
}
