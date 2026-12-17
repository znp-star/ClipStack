//! Recognises clipboard text that is nothing but a single link.

use std::sync::LazyLock;

use regex::Regex;

static LINK_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:https?://|www\.)\S+$").expect("link pattern is valid"));

/// Deliberately strict: text that merely mentions a URL stays plain text, so the link filter
/// really means "pasteable address".
pub fn is_single_link(text: Option<&str>) -> bool {
    let Some(text) = text else {
        return false;
    };
    let trimmed = text.trim();
    !trimmed.is_empty() && LINK_PATTERN.is_match(trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_single_links() {
        for text in [
            "https://example.com",
            "http://localhost:5080/path?q=1#frag",
            "www.github.com/dotnet",
            "HTTPS://EXAMPLE.COM/A",
            "  https://example.com/trimmed  ",
        ] {
            assert!(is_single_link(Some(text)), "{text}");
        }
    }

    #[test]
    fn rejects_everything_else() {
        for text in [
            "",
            "   ",
            "example.com",
            "看看这个 https://example.com",
            "https://example.com 和 https://other.com",
            "ftp://example.com/file",
            "mailto:someone@example.com",
        ] {
            assert!(!is_single_link(Some(text)), "{text}");
        }
        assert!(!is_single_link(None));
    }
}
