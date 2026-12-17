//! Serializable payloads shared with the React frontend. Field names are camelCase in JSON.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Appearance {
    pub dark: bool,
    pub mica: bool,
    pub accent: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemSummary {
    pub id: i64,
    pub clip_type: &'static str,
    pub is_link: bool,
    pub is_pinned: bool,
    pub is_sensitive: bool,
    pub preview: String,
    pub is_preview_trimmed: bool,
    pub thumb_url: Option<String>,
    pub show_pinned_header: bool,
    pub show_pinned_divider: bool,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CountsDto {
    pub all: i64,
    pub text: i64,
    pub links: i64,
    pub images: i64,
    pub files: i64,
    pub sensitive: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotDto {
    pub revision: u64,
    pub counts: CountsDto,
    pub pinned_count: i64,
    pub pinned_expanded: bool,
    pub items: Vec<ItemSummary>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsDto {
    pub retention_days: i32,
    pub sensitive_ttl_minutes: i32,
    pub theme: String,
    pub autostart: bool,
    pub show_preview_tip: bool,
    pub pinned_expanded: bool,
    pub hotkeys: BTreeMap<String, String>,
    pub paused: bool,
    pub version: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatusDto {
    /// idle / checking / upToDate / available / downloading / installing / error / unsupported
    pub phase: String,
    pub version: Option<String>,
    pub error: Option<String>,
    pub percent: Option<u32>,
    pub current_version: String,
}

impl UpdateStatusDto {
    pub fn idle() -> Self {
        Self {
            phase: "idle".to_string(),
            version: None,
            error: None,
            percent: None,
            current_version: env!("CARGO_PKG_VERSION").to_string(),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsPatchDto {
    pub retention_days: i32,
    pub sensitive_ttl_minutes: i32,
    pub autostart: bool,
    pub theme: String,
    pub show_preview_tip: bool,
    pub hotkeys: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewHintDto {
    pub id: i64,
    pub max_width: f64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewDto {
    pub text: Option<String>,
    /// Base64 PNG for sensitive images only; never fetched through a URL or cached on disk.
    pub image_base64: Option<String>,
    /// Non-sensitive preview URL served by the `clipstack://` protocol.
    pub image_url: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PasteResultDto {
    pub outcome: &'static str,
    pub reason: Option<String>,
}
