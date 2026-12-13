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

    pub fn hunter_schools() -> Self {
        Self::new(
            "hunterschools",
            "https://hunterschools.myschoolapp.com",
            "America/New_York",
        )
        .expect("Invalid built-in Hunter Schools configuration")
    }

    pub fn fixture() -> Self {
        Self::new(
            "corvus-fixture",
            "https://example.invalid",
            "America/New_York",
        )
        .expect("Invalid built-in fixture configuration")
    }

    pub fn from_env() -> Result<Self> {
        let profile = std::env::var("CORVUS_PROFILE").unwrap_or_else(|_| "fixture".into());

        match profile.as_str() {
            "hunter" | "hunterschools" => Ok(Self::hunter_schools()),
            "fixture" => Ok(Self::fixture()),

            "custom" => {
                let required = |key: &str| {
                    std::env::var(key).map_err(|_| Error::Configuration(format!("Missing {key}")))
                };

                Self::new(
                    required("CORVUS_INSTANCE_ID")?,
                    &required("CORVUS_BASE_URL")?,
                    &required("CORVUS_TIMEZONE")?,
                )
            }

            _ => Err(Error::Configuration(format!("Unknown profile: {profile}"))),
        }
    }
}
