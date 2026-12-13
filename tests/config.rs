use corvus::config::Config;

const TIMEZONE: &str = "America/New_York";
const VALID_URL: &str = "https://example.invalid";

#[test]
fn hunter_profile() {
    let config = Config::hunter_schools();

    assert_eq!(config.instance_id, "hunterschools");
    assert_eq!(
        config.base_url.host_str(),
        Some("hunterschools.myschoolapp.com"),
    );
    assert_eq!(config.timezone, chrono_tz::America::New_York);
}

#[test]
fn fixture_profile() {
    let config = Config::fixture();

    assert_eq!(config.instance_id, "corvus-fixture");
    assert_eq!(config.base_url.host_str(), Some("example.invalid"));
    assert_eq!(config.timezone, chrono_tz::America::New_York);
}

#[test]
fn custom_configuration() {
    let config = Config::new("test-school", VALID_URL, "Europe/London").unwrap();

    assert_eq!(config.instance_id, "test-school");
    assert_eq!(config.timezone, chrono_tz::Europe::London);
}

#[test]
fn rejects_empty_instance_ids() {
    for id in ["", " ", "\t", "\n"] {
        assert!(Config::new(id, VALID_URL, TIMEZONE).is_err());
    }
}

#[test]
fn rejects_invalid_urls() {
    for url in [
        "",
        "not-a-url",
        "http://example.invalid",
        "ftp://example.invalid",
        "https://user@example.invalid",
        "https://user:password@example.invalid",
        "https://example.invalid?token=test",
        "https://example.invalid#fragment",
    ] {
        assert!(
            Config::new("test", url, TIMEZONE).is_err(),
            "Accepted invalid URL: {url}",
        );
    }
}

#[test]
fn rejects_invalid_timezones() {
    for timezone in ["", "invalid", "Mars/Olympus_Mons"] {
        assert!(
            Config::new("test", VALID_URL, timezone).is_err(),
            "Accepted invalid timezone: {timezone}",
        );
    }
}

#[test]
fn fixture_upstream_rejects_institutional_identity() {
    use corvus::{adapter::Adapter, blackbaud::session::FixtureUpstream};
    use std::sync::Arc;

    let upstream = FixtureUpstream::from_json(include_str!("../fixtures/context.json")).unwrap();
    assert!(Adapter::new(Config::hunter_schools(), Arc::new(upstream)).is_err());
}
