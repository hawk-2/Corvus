//! The phone sign-in service. It listens on this machine only; the gateway authenticates
//! callers and forwards their requests here.
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use corvus::{
    hunter_login::School,
    signin::{SignIn, router},
};
use tracing_subscriber::EnvFilter;

const DEFAULT_PORT: u16 = 50061;

fn school_from_env() -> Result<School> {
    match std::env::var("CORVUS_PROFILE")
        .as_deref()
        .unwrap_or("hunter")
    {
        "hunter" | "hunterschools" => Ok(School::default()),
        "custom" => {
            let required = |key: &str| std::env::var(key).with_context(|| format!("missing {key}"));
            School::new(
                &required("CORVUS_INSTANCE_ID")?,
                &required("CORVUS_EMAIL_DOMAIN")?,
            )
        }
        other => bail!("sign-in supports the hunter and custom profiles, not {other:?}"),
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let key = std::env::var("CORVUS_SIGNIN_KEY")
        .context("CORVUS_SIGNIN_KEY is required (at least 32 random characters)")?;
    let port = match std::env::var("CORVUS_SIGNIN_PORT") {
        Ok(value) => value
            .parse()
            .context("CORVUS_SIGNIN_PORT must be a port number")?,
        Err(_) => DEFAULT_PORT,
    };
    let service = Arc::new(SignIn::new(school_from_env()?, &key)?);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    tracing::info!("corvus-signin listening on 127.0.0.1:{port}");
    axum::serve(listener, router(service))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
