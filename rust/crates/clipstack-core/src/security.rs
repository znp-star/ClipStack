//! Three-layer sensitivity judgement, evaluated on every clipboard update: the producer's
//! opt-out flag, the source application, then a few high-precision content patterns.
//!
//! Precision matters more than recall here: a wrong hit keeps a harmless entry in memory for a
//! few minutes, a missed hit writes a password to disk.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use crate::models::{ClipPayload, ClipType};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SensitivityReason {
    None,
    /// The producer asked the history/cloud not to keep the content.
    ProducerOptOut,
    /// It came from a password manager or a private browser window.
    Source,
    /// Its text matches a secret pattern (keys, tokens, card numbers).
    Content,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SensitivityVerdict {
    pub is_sensitive: bool,
    pub reason: SensitivityReason,
    pub detail: Option<String>,
}

impl SensitivityVerdict {
    pub const CLEAN: Self = Self {
        is_sensitive: false,
        reason: SensitivityReason::None,
        detail: None,
    };

    pub fn flagged(reason: SensitivityReason, detail: impl Into<String>) -> Self {
        Self {
            is_sensitive: true,
            reason,
            detail: Some(detail.into()),
        }
    }
}

const BLOCKED_APPS: &[&str] = &[
    "keepass",
    "1password",
    "bitwarden",
    "lastpass",
    "dashlane",
    "enpass",
    "proton pass",
];

const PRIVATE_BROWSING_HINTS: &[&str] = &[
    "inprivate",
    "incognito",
    "private browsing",
    "无痕",
    "隐私浏览",
    "隐身模式",
];

static PRIVATE_KEY_BLOCK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----").expect("private key pattern is valid")
});
static AWS_ACCESS_KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bAKIA[0-9A-Z]{16}\b").expect("aws key pattern is valid"));
static GITHUB_TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bgh[pousr]_[A-Za-z0-9]{36,}\b").expect("github token pattern is valid")
});
static OPENAI_KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bsk-[A-Za-z0-9]{32,}\b").expect("openai key pattern is valid"));
/// 13–19 digits, optionally grouped with single spaces or dashes. The lookarounds of the
/// original .NET regex are checked manually around each match.
static CARD_CANDIDATE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\d(?:[ -]?\d){12,18}").expect("card candidate pattern is valid"));

pub fn evaluate(payload: &ClipPayload) -> SensitivityVerdict {
    if payload.excluded {
        return SensitivityVerdict::flagged(
            SensitivityReason::ProducerOptOut,
            "producer opted out",
        );
    }

    if is_blocked_source(
        payload.source_app.as_deref(),
        payload.source_title.as_deref(),
    ) {
        return SensitivityVerdict::flagged(
            SensitivityReason::Source,
            payload
                .source_app
                .clone()
                .unwrap_or_else(|| "private window".to_string()),
        );
    }

    if payload.clip_type == ClipType::Text && looks_like_secret(payload.text.as_deref()) {
        return SensitivityVerdict::flagged(SensitivityReason::Content, "secret pattern");
    }

    SensitivityVerdict::CLEAN
}

pub fn is_blocked_source(app: Option<&str>, title: Option<&str>) -> bool {
    if let Some(app) = app.filter(|value| !value.is_empty()) {
        let file_name = Path::new(app)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(app);
        let stem = file_name
            .rsplit_once('.')
            .map(|(stem, _)| stem)
            .unwrap_or(file_name)
            .to_lowercase();

        if BLOCKED_APPS.iter().any(|blocked| stem.contains(blocked)) {
            return true;
        }
    }

    let Some(title) = title.filter(|value| !value.is_empty()) else {
        return false;
    };

    let lowered = title.to_lowercase();
    PRIVATE_BROWSING_HINTS
        .iter()
        .any(|hint| lowered.contains(hint))
}

pub fn looks_like_secret(text: Option<&str>) -> bool {
    let Some(text) = text.filter(|value| !value.is_empty()) else {
        return false;
    };

    // The shortest pattern (AKIA…) is 20 ASCII characters; keep a cheap length floor.
    if text.len() < 13 {
        return false;
    }

    if PRIVATE_KEY_BLOCK.is_match(text)
        || AWS_ACCESS_KEY.is_match(text)
        || GITHUB_TOKEN.is_match(text)
        || OPENAI_KEY.is_match(text)
    {
        return true;
    }

    for candidate in CARD_CANDIDATE.find_iter(text) {
        let start_ok = text[..candidate.start()]
            .chars()
            .next_back()
            .is_none_or(|ch| !ch.is_ascii_digit());
        let end_ok = text[candidate.end()..]
            .chars()
            .next()
            .is_none_or(|ch| !ch.is_ascii_digit());

        if !start_ok || !end_ok {
            continue;
        }

        let digits: Vec<u8> = candidate
            .as_str()
            .bytes()
            .filter(u8::is_ascii_digit)
            .map(|byte| byte - b'0')
            .collect();

        if (13..=19).contains(&digits.len()) && passes_luhn(&digits) {
            return true;
        }
    }

    false
}

/// Luhn checksum, which is what keeps arbitrary long numbers out of the sensitive queue.
fn passes_luhn(digits: &[u8]) -> bool {
    let mut sum = 0u32;
    let mut double = false;

    for &digit in digits.iter().rev() {
        let mut value = u32::from(digit);
        if double {
            value *= 2;
            if value > 9 {
                value -= 9;
            }
        }

        sum += value;
        double = !double;
    }

    sum.is_multiple_of(10)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn evaluate_text(text: &str, app: Option<&str>, title: Option<&str>) -> SensitivityVerdict {
        let payload = ClipPayload::for_text(text, None, None)
            .with_source(app.map(str::to_owned), title.map(str::to_owned));
        evaluate(&payload)
    }

    #[test]
    fn producer_opt_out_wins() {
        let verdict = evaluate(&ClipPayload::for_text("plain", None, None).with_excluded(true));
        assert!(verdict.is_sensitive);
        assert_eq!(verdict.reason, SensitivityReason::ProducerOptOut);
    }

    #[test]
    fn password_managers_are_sensitive() {
        for app in [
            "KeePass",
            "1Password",
            "Bitwarden",
            "LastPass",
            "C:\\Tools\\KeePassXC.exe",
        ] {
            let verdict = evaluate_text("any text", Some(app), Some("vault"));
            assert!(verdict.is_sensitive, "{app}");
            assert_eq!(verdict.reason, SensitivityReason::Source);
        }
    }

    #[test]
    fn private_browsing_titles_are_sensitive() {
        for title in [
            "New tab - InPrivate",
            "Example - Incognito",
            "百度一下 - 无痕窗口",
        ] {
            let verdict = evaluate_text("any text", Some("chrome"), Some(title));
            assert!(verdict.is_sensitive, "{title}");
            assert_eq!(verdict.reason, SensitivityReason::Source);
        }
    }

    #[test]
    fn secret_patterns_are_sensitive() {
        let github_token = format!("ghp_{}", "a1B2".repeat(10));
        let openai_key = format!("sk-{}", "Ab3".repeat(12));
        let texts = [
            "-----BEGIN RSA PRIVATE KEY-----".to_string(),
            "AKIAIOSFODNN7EXAMPLE".to_string(),
            github_token,
            openai_key,
            "card 4111 1111 1111 1111 on file".to_string(),
            "4111111111111111".to_string(),
            "4111-1111-1111-1111".to_string(),
        ];

        for text in texts {
            let verdict = evaluate_text(&text, None, None);
            assert!(verdict.is_sensitive, "{text}");
            assert_eq!(verdict.reason, SensitivityReason::Content, "{text}");
        }
    }

    #[test]
    fn ordinary_text_stays_clean() {
        for text in [
            "hello world",
            "订单 2026-10-30 编号 12345",
            "4111 1111 1111 1112", // same shape as a card, but the checksum fails
            "1234567890123",
            "12345678901234567890", // longer than a card number
        ] {
            let verdict = evaluate_text(text, None, None);
            assert!(!verdict.is_sensitive, "{text}");
            assert_eq!(verdict.reason, SensitivityReason::None);
        }
    }

    #[test]
    fn images_without_source_or_flag_stay_clean() {
        let verdict = evaluate(&ClipPayload::for_image([1, 2, 3]));
        assert!(!verdict.is_sensitive);
    }

    #[test]
    fn blocked_source_requires_matching_name_or_title() {
        assert!(is_blocked_source(Some("Bitwarden.exe"), None));
        assert!(is_blocked_source(None, Some("无痕模式")));
        assert!(!is_blocked_source(Some("notepad"), Some("notes")));
    }
}
