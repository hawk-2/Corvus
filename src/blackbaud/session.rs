use crate::{blackbaud::models::Context, error::Result};

#[tonic::async_trait]
pub trait Upstream: Send + Sync {
    async fn context(&self) -> Result<Context>;
}

#[derive(Clone)]
pub struct FixtureUpstream {
    context: Context,
}

impl FixtureUpstream {
    pub fn new(context: Context) -> Self {
        Self { context }
    }

    pub fn from_json(json: &str) -> Result<Self> {
        Ok(Self {
            context: serde_json::from_str(json)?,
        })
    }
}

#[tonic::async_trait]
impl Upstream for FixtureUpstream {
    async fn context(&self) -> Result<Context> {
        Ok(self.context.clone())
    }
}
