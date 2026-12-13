use chrono_tz::Tz;
use url::Url;

use crate::error::{Error, Result};

#[derive(Debug, Clone)]
pub struct Config {
    pub instance_id: String,
    pub base_url: Url,
    pub timezone: Tz,
}

impl Config {
    pub fn new(instance_id: impl Into<String>, base_url: &str, timezone: &str) -> Result<Self> {
        let instance_id = instance_id.into();

        if instance_id.trim().is_empty() {
            return Err(Error::Configuration("Empty instance ID".into()));
        }

        let base_url = Url::parse(base_url).map_err(|e| Error::Configuration(e.to_string()))?;

        if base_url.scheme() != "https"
            || base_url.host_str().is_none()
            || !base_url.username().is_empty()
            || base_url.password().is_some()
            || base_url.query().is_some()
            || base_url.fragment().is_some()
        {
            return Err(Error::Configuration(
                "Expected a valid HTTPS upstream URL".into(),
            ));
        }

        let timezone = timezone
            .parse::<Tz>()
            .map_err(|_| Error::Configuration("Invalid IANA timezone".into()))?;

        Ok(Self {
            instance_id,
            base_url,
            timezone,
        })
    }
}
