use std::sync::Arc;

use chrono::Utc;
use prost_types::Timestamp;

use crate::{
    blackbaud::{models::Context, session::Upstream},
    config::Config,
    error::Result,
    identity::Identity,
};

#[derive(Clone)]
pub struct Adapter {
    pub config: Arc<Config>,
    pub identity: Identity,
    pub connection_id: String,
    pub established_at: Timestamp,

    upstream: Arc<dyn Upstream>,
}

impl Adapter {
    pub fn new(config: Config, upstream: Arc<dyn Upstream>) -> Result<Self> {
        let identity = Identity::new(config.instance_id.clone())?;

        let now = Utc::now();

        Ok(Self {
            config: Arc::new(config),
            identity,
            connection_id: uuid::Uuid::new_v4().to_string(),
            established_at: Timestamp {
                seconds: now.timestamp(),
                nanos: now.timestamp_subsec_nanos() as i32,
            },
            upstream,
        })
    }

    pub async fn context(&self) -> Result<Context> {
        self.upstream.context().await
    }
}
