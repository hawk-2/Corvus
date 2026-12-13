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

    pub(crate) upstream: Arc<dyn Upstream>,
    pub(crate) page_key: uuid::Uuid,
}

impl Adapter {
    pub fn new(config: Config, upstream: Arc<dyn Upstream>) -> Result<Self> {
        if upstream.fixture()
            && (config.instance_id != Config::fixture().instance_id
                || config.base_url != Config::fixture().base_url)
        {
            return Err(crate::error::Error::Configuration(
                "Fixture data requires the reserved fixture instance".into(),
            ));
        }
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
            page_key: uuid::Uuid::new_v4(),
        })
    }

    pub async fn context(&self) -> Result<Context> {
        self.upstream.context().await
    }
}

impl Adapter {
    pub(crate) async fn current_user_ref(&self) -> Result<lmspec::common::v1::ResourceRef> {
        let id = self
            .context()
            .await?
            .user_info
            .and_then(|user| user.user_id)
            .filter(|id| *id > 0)
            .ok_or(crate::error::Error::Unauthenticated)?;
        Ok(self
            .identity
            .reference(lmspec::common::v1::ResourceKind::User, id))
    }
}
