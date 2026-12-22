use serde::{Deserialize, Deserializer};
use serde_json::Value;

const MISSING_NUMBER: i64 = i32::MIN as i64;

pub fn optional_integer<'de, D>(deserializer: D) -> Result<Option<i64>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;

    let number = match value {
        Value::Null => None,
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    };

    Ok(number.filter(|n| *n != MISSING_NUMBER))
}

pub fn optional_flag<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;

    Ok(match value {
        Value::Bool(b) => Some(b),
        Value::Number(n) => match n.as_i64() {
            Some(0) => Some(false),
            Some(1) => Some(true),
            _ => None,
        },
        _ => None,
    })
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Group {
    pub group_name: String,

    #[serde(default, deserialize_with = "optional_integer")]
    pub section_id: Option<i64>,

    #[serde(default, deserialize_with = "optional_integer")]
    pub lead_section_id: Option<i64>,

    pub category: Option<String>,
    pub owner_name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct UserInfo {
    #[serde(default, deserialize_with = "optional_integer")]
    pub user_id: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Context {
    pub user_info: Option<UserInfo>,

    #[serde(default)]
    pub groups: Vec<Group>,
}

pub mod classroom;
pub mod extras;

fn required_id<'de, D: Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    optional_integer(d)?
        .filter(|id| *id > 0)
        .ok_or_else(|| serde::de::Error::custom("Expected a positive provider identifier"))
}

fn optional_number<'de, D: Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    let value = Value::deserialize(d)?;
    let number = match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    };
    Ok(number.filter(|n| n.is_finite() && *n != MISSING_NUMBER as f64))
}

pub(super) fn provider_flag<'de, D: Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    let value = Value::deserialize(d)?;
    Ok(match value {
        Value::Bool(b) => Some(b),
        Value::Number(n) => n.as_i64().filter(|n| *n != MISSING_NUMBER).map(|n| n != 0),
        _ => None,
    })
}

/// Blackbaud sends null for an empty list in some replies.
fn list_or_none<'de, D, T>(deserializer: D) -> std::result::Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    Ok(Option::deserialize(deserializer)?.unwrap_or_default())
}
