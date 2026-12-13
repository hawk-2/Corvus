use lmspec::common::v1::{ResourceKind, ResourceMetadata, ResourceRef};

use crate::error::{Error, Result};

pub const PROVIDER_ID: &str = "blackbaud";

#[derive(Debug, Clone)]
pub struct Identity {
    instance_id: String,
}

impl Identity {
    pub fn new(instance_id: impl Into<String>) -> Result<Self> {
        let instance_id = instance_id.into();

        if instance_id.trim().is_empty() {
            return Err(Error::Configuration("Instance ID cannot be empty".into()));
        }

        Ok(Self { instance_id })
    }

    pub fn instance_id(&self) -> &str {
        &self.instance_id
    }

    pub fn reference(&self, kind: ResourceKind, id: impl ToString) -> ResourceRef {
        ResourceRef {
            provider_id: PROVIDER_ID.into(),
            instance_id: self.instance_id.clone(),
            kind: kind as i32,
            resource_id: id.to_string(),
        }
    }

    pub fn metadata(&self, kind: ResourceKind, id: impl ToString) -> ResourceMetadata {
        let now = chrono::Utc::now();

        ResourceMetadata {
            r#ref: Some(self.reference(kind, id)),
            observed_at: Some(prost_types::Timestamp {
                seconds: now.timestamp(),
                nanos: now.timestamp_subsec_nanos() as i32,
            }),
            ..Default::default()
        }
    }

    pub fn validate<'a>(
        &self,
        reference: &'a ResourceRef,
        expected: ResourceKind,
    ) -> Result<&'a str> {
        if reference.provider_id != PROVIDER_ID {
            return Err(Error::InvalidRequest("Provider mismatch".into()));
        }

        if reference.instance_id != self.instance_id {
            return Err(Error::InvalidRequest("Instance mismatch".into()));
        }

        if reference.kind != expected as i32 {
            return Err(Error::InvalidRequest("Resource kind mismatch".into()));
        }

        if reference.resource_id.trim().is_empty() {
            return Err(Error::InvalidRequest("Empty resource ID".into()));
        }

        Ok(&reference.resource_id)
    }
}

/// Delimit nonnegative numeric components without losing their boundaries.
pub fn composite(first: i64, second: i64) -> String {
    format!("{first}:{second}")
}
