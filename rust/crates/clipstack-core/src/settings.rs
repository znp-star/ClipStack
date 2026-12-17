//! Settings and hotkey gestures.
//!
//! `settings.json` is shared with the WPF build: property names stay PascalCase and unknown
//! keys are ignored, so an older or newer build can read the same file.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::ops::{BitAnd, BitOr};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};

// ---------------------------------------------------------------------------------------------
// Hotkey modifiers and gestures
// ---------------------------------------------------------------------------------------------

/// Hotkey modifier flags, mirroring the Win32 `MOD_*` values.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HotkeyModifiers(u32);

impl HotkeyModifiers {
    pub const NONE: Self = Self(0);
    pub const ALT: Self = Self(0x0001);
    pub const CONTROL: Self = Self(0x0002);
    pub const SHIFT: Self = Self(0x0004);
    pub const WIN: Self = Self(0x0008);

    pub const fn bits(self) -> u32 {
        self.0
    }

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }
}

impl BitOr for HotkeyModifiers {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl BitAnd for HotkeyModifiers {
    type Output = Self;

    fn bitand(self, rhs: Self) -> Self::Output {
        Self(self.0 & rhs.0)
    }
}

/// A key combination such as `Ctrl+Shift+V`, stored as a virtual-key code plus modifier flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HotkeyGesture {
    pub virtual_key: i32,
    pub modifiers: HotkeyModifiers,
}

impl HotkeyGesture {
    /// The "unset" gesture: an empty box in the settings window.
    pub const NONE: Self = Self {
        virtual_key: 0,
        modifiers: HotkeyModifiers::NONE,
    };

    pub const fn is_empty(self) -> bool {
        self.virtual_key == 0
    }

    /// True when the gesture has no modifier at all, which is only sane for panel keys.
    pub const fn is_bare(self) -> bool {
        self.modifiers.is_empty()
    }

    pub fn format(self) -> String {
        if self.is_empty() {
            return String::new();
        }

        let mut parts = Vec::with_capacity(5);
        if self.modifiers.contains(HotkeyModifiers::CONTROL) {
            parts.push("Ctrl".to_string());
        }
        if self.modifiers.contains(HotkeyModifiers::SHIFT) {
            parts.push("Shift".to_string());
        }
        if self.modifiers.contains(HotkeyModifiers::ALT) {
            parts.push("Alt".to_string());
        }
        if self.modifiers.contains(HotkeyModifiers::WIN) {
            parts.push("Win".to_string());
        }

        parts.push(key_name(self.virtual_key));
        parts.join("+")
    }

    /// Parses notation as written in the settings file. Unknown key names and a missing key
    /// are both failures, so a typo falls back to the default instead of disabling an action.
    pub fn parse(text: &str) -> Option<Self> {
        if text.trim().is_empty() {
            return None;
        }

        let mut modifiers = HotkeyModifiers::NONE;
        let mut virtual_key = 0;

        for raw in text.split('+').filter(|part| !part.is_empty()) {
            let token = raw.trim();
            if token.is_empty() {
                continue;
            }

            match token.to_lowercase().as_str() {
                "ctrl" | "control" => {
                    modifiers = modifiers | HotkeyModifiers::CONTROL;
                    continue;
                }
                "shift" => {
                    modifiers = modifiers | HotkeyModifiers::SHIFT;
                    continue;
                }
                "alt" => {
                    modifiers = modifiers | HotkeyModifiers::ALT;
                    continue;
                }
                "win" | "windows" => {
                    modifiers = modifiers | HotkeyModifiers::WIN;
                    continue;
                }
                _ => {}
            }

            // A second key token means the string is malformed ("Ctrl+A+B").
            if virtual_key != 0 {
                return None;
            }

            virtual_key = try_parse_key_name(token)?;
        }

        if virtual_key == 0 {
            return None;
        }

        Some(Self {
            virtual_key,
            modifiers,
        })
    }
}

const NAMED_KEYS: &[(i32, &str)] = &[
    (0x08, "Backspace"),
    (0x09, "Tab"),
    (0x0D, "Enter"),
    (0x1B, "Esc"),
    (0x20, "Space"),
    (0x21, "PageUp"),
    (0x22, "PageDown"),
    (0x23, "End"),
    (0x24, "Home"),
    (0x25, "Left"),
    (0x26, "Up"),
    (0x27, "Right"),
    (0x28, "Down"),
    (0x2D, "Insert"),
    (0x2E, "Delete"),
    (0x5B, "LWin"),
    (0x5C, "RWin"),
    (0x6A, "NumMultiply"),
    (0x6B, "NumAdd"),
    (0x6D, "NumSubtract"),
    (0x6E, "NumDecimal"),
    (0x6F, "NumDivide"),
    (0xBA, "Semicolon"),
    (0xBB, "Plus"),
    (0xBC, "Comma"),
    (0xBD, "Minus"),
    (0xBE, "Period"),
    (0xBF, "Slash"),
    (0xC0, "Tilde"),
    (0xDB, "LBracket"),
    (0xDC, "Backslash"),
    (0xDD, "RBracket"),
    (0xDE, "Quote"),
];

/// Parses a key token into a Win32 virtual-key code.
pub fn try_parse_key_name(token: &str) -> Option<i32> {
    let name = token.trim();
    if name.is_empty() {
        return None;
    }

    for (virtual_key, label) in NAMED_KEYS {
        if label.eq_ignore_ascii_case(name) {
            return Some(*virtual_key);
        }
    }

    if name.len() == 1 {
        let byte = name.as_bytes()[0];
        if byte.is_ascii_alphabetic() {
            return Some(i32::from(byte.to_ascii_uppercase()));
        }
        if byte.is_ascii_digit() {
            return Some(i32::from(byte));
        }
        return None;
    }

    if (2..=3).contains(&name.len())
        && name.as_bytes()[0].eq_ignore_ascii_case(&b'F')
        && let Ok(index) = name[1..].parse::<i32>()
        && (1..=24).contains(&index)
    {
        return Some(0x70 + index - 1);
    }

    None
}

/// Formats a virtual-key code as the canonical key name.
pub fn key_name(virtual_key: i32) -> String {
    for (value, label) in NAMED_KEYS {
        if *value == virtual_key {
            return (*label).to_string();
        }
    }

    if (i32::from(b'A')..=i32::from(b'Z')).contains(&virtual_key)
        || (i32::from(b'0')..=i32::from(b'9')).contains(&virtual_key)
    {
        return char::from_u32(virtual_key as u32)
            .map(String::from)
            .unwrap_or_default();
    }

    if (0x70..=0x87).contains(&virtual_key) {
        return format!("F{}", virtual_key - 0x70 + 1);
    }

    format!("0x{virtual_key:02X}")
}

// ---------------------------------------------------------------------------------------------
// Hotkey actions
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HotkeyAction {
    ShowPanel,
    FocusSearch,
    Paste,
    PastePlain,
    Delete,
    Edit,
    Pin,
    CycleFilter,
    ClearHistory,
}

impl HotkeyAction {
    pub const ALL: [Self; 9] = [
        Self::ShowPanel,
        Self::FocusSearch,
        Self::Paste,
        Self::PastePlain,
        Self::Delete,
        Self::Edit,
        Self::Pin,
        Self::CycleFilter,
        Self::ClearHistory,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::ShowPanel => "showPanel",
            Self::FocusSearch => "focusSearch",
            Self::Paste => "paste",
            Self::PastePlain => "pastePlain",
            Self::Delete => "delete",
            Self::Edit => "edit",
            Self::Pin => "pin",
            Self::CycleFilter => "cycleFilter",
            Self::ClearHistory => "clearHistory",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::ShowPanel => "唤出面板",
            Self::FocusSearch => "聚焦搜索",
            Self::Paste => "粘贴",
            Self::PastePlain => "粘贴为纯文本",
            Self::Delete => "删除条目",
            Self::Edit => "编辑条目",
            Self::Pin => "置顶 / 取消置顶",
            Self::CycleFilter => "切换过滤条",
            Self::ClearHistory => "清空历史",
        }
    }

    pub const fn default_text(self) -> &'static str {
        match self {
            Self::ShowPanel => "Ctrl+Shift+V",
            Self::FocusSearch => "Ctrl+F",
            Self::Paste => "Enter",
            Self::PastePlain => "Ctrl+Enter",
            Self::Delete => "Delete",
            Self::Edit => "F2",
            Self::Pin => "Ctrl+P",
            Self::CycleFilter => "Ctrl+Tab",
            Self::ClearHistory => "Ctrl+Shift+Delete",
        }
    }

    pub const fn is_global(self) -> bool {
        matches!(self, Self::ShowPanel)
    }

    pub fn default_gesture(self) -> HotkeyGesture {
        HotkeyGesture::parse(self.default_text()).unwrap_or(HotkeyGesture::NONE)
    }
}

pub type HotkeyTable = BTreeMap<HotkeyAction, HotkeyGesture>;

/// Builds the effective table: a stored entry overrides the default only when it parses, so a
/// hand-edited typo degrades to the default rather than to a dead key.
pub fn resolve_hotkeys(stored: Option<&BTreeMap<String, String>>) -> HotkeyTable {
    let mut resolved = BTreeMap::new();

    for action in HotkeyAction::ALL {
        let mut gesture = action.default_gesture();
        if let Some(stored) = stored
            && let Some((_, text)) = stored
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(action.id()))
            && let Some(parsed) = HotkeyGesture::parse(text)
        {
            gesture = parsed;
        }
        resolved.insert(action, gesture);
    }

    resolved
}

pub fn hotkeys_to_settings(table: &HotkeyTable) -> BTreeMap<String, String> {
    table
        .iter()
        .map(|(action, gesture)| {
            (
                action.id().to_string(),
                if gesture.is_empty() {
                    String::new()
                } else {
                    gesture.format()
                },
            )
        })
        .collect()
}

/// Rejects gestures that would break something: a modifier on its own, a global hotkey with
/// no modifier, or a duplicate.
pub fn validate_hotkey(
    action: HotkeyAction,
    gesture: HotkeyGesture,
    table: &HotkeyTable,
) -> Result<(), String> {
    if gesture.is_empty() {
        return Err("请按下一个快捷键".to_string());
    }

    if is_modifier_key(gesture.virtual_key) {
        return Err("需要同时按一个非修饰键".to_string());
    }

    if action.is_global() && gesture.is_bare() {
        return Err("全局快捷键至少要带 Ctrl / Alt / Shift / Win 之一".to_string());
    }

    for (other, other_gesture) in table {
        if *other != action && *other_gesture == gesture {
            return Err(format!("与「{}」重复", other.label()));
        }
    }

    Ok(())
}

/// Same virtual key and exactly the same modifiers; Caps Lock / Num Lock do not matter.
pub fn matches_gesture(
    gesture: HotkeyGesture,
    virtual_key: i32,
    modifiers: HotkeyModifiers,
) -> bool {
    !gesture.is_empty() && gesture.virtual_key == virtual_key && gesture.modifiers == modifiers
}

/// True for keys that only modify others; they can never be a gesture on their own.
pub fn is_modifier_key(virtual_key: i32) -> bool {
    matches!(
        virtual_key,
        0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0..=0xA5 | 0x5D
    )
}

// ---------------------------------------------------------------------------------------------
// Application settings
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "PascalCase")]
pub struct AppSettings {
    pub retention_days: i32,
    pub sensitive_ttl_minutes: i32,
    pub max_item_bytes: i64,
    pub theme: String,
    pub autostart: bool,
    pub show_preview_tip: bool,
    pub pinned_expanded: bool,
    #[serde(deserialize_with = "map_or_default")]
    pub panel_geometry: BTreeMap<String, PanelGeometry>,
    #[serde(deserialize_with = "map_or_default")]
    pub hotkeys: BTreeMap<String, String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            retention_days: 2,
            sensitive_ttl_minutes: 10,
            max_item_bytes: 10 * 1024 * 1024,
            theme: "system".to_string(),
            autostart: true,
            show_preview_tip: true,
            pinned_expanded: true,
            panel_geometry: BTreeMap::new(),
            hotkeys: BTreeMap::new(),
        }
    }
}

impl AppSettings {
    /// Effective hotkey bindings for the nine actions.
    pub fn resolved_hotkeys(&self) -> HotkeyTable {
        resolve_hotkeys(Some(&self.hotkeys))
    }

    /// Panel bounds remembered for a monitor; device names are case-insensitive like the
    /// original `OrdinalIgnoreCase` dictionary.
    pub fn geometry_for(&self, device: &str) -> Option<&PanelGeometry> {
        self.panel_geometry
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(device))
            .map(|(_, geometry)| geometry)
    }
}

/// Panel bounds as remembered per monitor, in device-independent pixels plus the DPI they
/// were saved at.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "PascalCase")]
pub struct PanelGeometry {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub dpi: f64,
}

impl Default for PanelGeometry {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
            dpi: 96.0,
        }
    }
}

fn map_or_default<'de, D, K, V>(deserializer: D) -> Result<BTreeMap<K, V>, D::Error>
where
    D: Deserializer<'de>,
    K: Deserialize<'de> + Ord,
    V: Deserialize<'de>,
{
    Ok(Option::<BTreeMap<K, V>>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Clone, Debug)]
pub struct SettingsStore {
    path: PathBuf,
    current: AppSettings,
}

impl SettingsStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            current: AppSettings::default(),
        }
    }

    pub fn current(&self) -> &AppSettings {
        &self.current
    }

    pub fn current_mut(&mut self) -> &mut AppSettings {
        &mut self.current
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Loads settings, falling back to defaults when the file is missing or corrupt.
    pub fn load(&mut self) -> &AppSettings {
        self.current = match fs::read_to_string(&self.path) {
            Ok(json) => parse_settings(&json).unwrap_or_default(),
            Err(_) => AppSettings::default(),
        };
        &self.current
    }

    /// Writes atomically (temp file + replace) so a crash cannot truncate the settings.
    pub fn save(&self) -> io::Result<()> {
        if let Some(directory) = self.path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
            fs::create_dir_all(directory)?;
        }

        let json = serde_json::to_string_pretty(&self.current)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;

        let mut temp = self.path.clone().into_os_string();
        temp.push(".tmp");
        let temp = PathBuf::from(temp);

        fs::write(&temp, json)?;
        fs::rename(&temp, &self.path)?;
        Ok(())
    }
}

/// Parses a settings document; exposed so tests can feed hand-edited JSON.
pub fn parse_settings(json: &str) -> Option<AppSettings> {
    serde_json::from_str::<AppSettings>(json).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(name: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "clipstack-settings-{name}-{}-{stamp}",
            std::process::id()
        ))
    }

    #[test]
    fn parses_modifiers_keys_and_named_keys() {
        let cases = [
            (
                "Ctrl+Shift+V",
                0x56,
                HotkeyModifiers::CONTROL | HotkeyModifiers::SHIFT,
            ),
            ("ctrl+f", 0x46, HotkeyModifiers::CONTROL),
            ("Enter", 0x0D, HotkeyModifiers::NONE),
            ("F2", 0x71, HotkeyModifiers::NONE),
            ("F24", 0x87, HotkeyModifiers::NONE),
            (
                "Ctrl+Shift+Delete",
                0x2E,
                HotkeyModifiers::CONTROL | HotkeyModifiers::SHIFT,
            ),
            (
                "Win+Alt+Space",
                0x20,
                HotkeyModifiers::WIN | HotkeyModifiers::ALT,
            ),
        ];

        for (text, virtual_key, modifiers) in cases {
            let gesture = HotkeyGesture::parse(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(gesture.virtual_key, virtual_key, "{text}");
            assert_eq!(gesture.modifiers, modifiers, "{text}");
        }
    }

    #[test]
    fn rejects_malformed_text() {
        for text in ["", "   ", "Ctrl+Shift", "Ctrl+A+B", "Ctrl+Nope", "F25"] {
            assert!(HotkeyGesture::parse(text).is_none(), "{text}");
        }
        assert!(HotkeyGesture::NONE.is_empty());
    }

    #[test]
    fn format_round_trips_through_parse() {
        for text in [
            "Ctrl+Shift+V",
            "Enter",
            "Ctrl+Enter",
            "Ctrl+Tab",
            "Ctrl+Shift+Delete",
            "Alt+Win+Space",
            "Ctrl+Shift+Alt+Win+V",
        ] {
            let gesture = HotkeyGesture::parse(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(gesture.format(), text);
            assert_eq!(HotkeyGesture::parse(&gesture.format()), Some(gesture));
        }
        assert_eq!(HotkeyGesture::NONE.format(), "");
    }

    #[test]
    fn resolve_falls_back_to_defaults_for_missing_or_broken_entries() {
        let mut stored = BTreeMap::new();
        stored.insert("showPanel".to_string(), "Ctrl+Alt+Space".to_string());
        stored.insert("paste".to_string(), "not a key".to_string());

        let table = resolve_hotkeys(Some(&stored));

        assert_eq!(table.len(), 9);
        assert_eq!(
            table[&HotkeyAction::ShowPanel],
            HotkeyGesture {
                virtual_key: 0x20,
                modifiers: HotkeyModifiers::CONTROL | HotkeyModifiers::ALT,
            }
        );
        assert_eq!(
            table[&HotkeyAction::Paste],
            HotkeyAction::Paste.default_gesture()
        );
        assert_eq!(
            table[&HotkeyAction::Edit],
            HotkeyAction::Edit.default_gesture()
        );
    }

    #[test]
    fn defaults_are_unique_and_valid_for_their_scope() {
        let table = resolve_hotkeys(None);
        let unique: std::collections::BTreeSet<_> = table.values().copied().collect();
        assert_eq!(table.len(), unique.len());

        for (action, gesture) in &table {
            assert!(
                validate_hotkey(*action, *gesture, &table).is_ok(),
                "{action:?}: {:?}",
                validate_hotkey(*action, *gesture, &table)
            );
        }

        assert!(HotkeyAction::ShowPanel.is_global());
        assert!(!HotkeyAction::Paste.is_global());
    }

    #[test]
    fn to_settings_round_trips_through_resolve() {
        let mut table = resolve_hotkeys(None);
        table.insert(
            HotkeyAction::Pin,
            HotkeyGesture {
                virtual_key: 0x51,
                modifiers: HotkeyModifiers::CONTROL | HotkeyModifiers::SHIFT,
            },
        );

        let restored = resolve_hotkeys(Some(&hotkeys_to_settings(&table)));
        assert_eq!(table, restored);
    }

    #[test]
    fn validation_rejects_duplicates_bare_global_keys_and_modifier_only() {
        let table = resolve_hotkeys(None);

        let conflict =
            validate_hotkey(HotkeyAction::Pin, table[&HotkeyAction::Paste], &table).unwrap_err();
        assert!(conflict.contains("粘贴"), "{conflict}");

        let bare = validate_hotkey(
            HotkeyAction::ShowPanel,
            HotkeyGesture {
                virtual_key: 0x56,
                modifiers: HotkeyModifiers::NONE,
            },
            &table,
        )
        .unwrap_err();
        assert!(bare.contains("全局"), "{bare}");

        let modifier_only = validate_hotkey(
            HotkeyAction::Paste,
            HotkeyGesture {
                virtual_key: 0x11,
                modifiers: HotkeyModifiers::CONTROL,
            },
            &table,
        )
        .unwrap_err();
        assert!(modifier_only.contains("非修饰键"), "{modifier_only}");

        assert!(
            validate_hotkey(
                HotkeyAction::Edit,
                HotkeyGesture {
                    virtual_key: 0x72,
                    modifiers: HotkeyModifiers::NONE,
                },
                &table,
            )
            .is_ok()
        );
    }

    #[test]
    fn matches_compares_modifiers_exactly() {
        let gesture = HotkeyGesture {
            virtual_key: 0x50,
            modifiers: HotkeyModifiers::CONTROL,
        };

        assert!(matches_gesture(gesture, 0x50, HotkeyModifiers::CONTROL));
        assert!(!matches_gesture(
            gesture,
            0x50,
            HotkeyModifiers::CONTROL | HotkeyModifiers::SHIFT
        ));
        assert!(!matches_gesture(gesture, 0x51, HotkeyModifiers::CONTROL));
        assert!(!matches_gesture(
            HotkeyGesture::NONE,
            0x50,
            HotkeyModifiers::NONE
        ));
    }

    #[test]
    fn settings_round_trip_keeps_legacy_pascal_case_names() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("settings.json");
        let mut store = SettingsStore::new(&path);
        store.load();

        store.current_mut().retention_days = 7;
        store.current_mut().theme = "dark".to_string();
        store
            .current_mut()
            .hotkeys
            .insert("showPanel".to_string(), "Ctrl+Alt+Space".to_string());
        store.current_mut().panel_geometry.insert(
            r"\\.\DISPLAY1".to_string(),
            PanelGeometry {
                x: 100.0,
                y: 200.0,
                width: 420.0,
                height: 520.0,
                dpi: 144.0,
            },
        );
        store.save().expect("save settings");

        let json = fs::read_to_string(&path).expect("read settings");
        assert!(json.contains("\"RetentionDays\": 7"));
        assert!(json.contains("\"Theme\": \"dark\""));
        assert!(json.contains("\"Dpi\": 144.0"));

        let mut reloaded = SettingsStore::new(&path);
        reloaded.load();
        assert_eq!(reloaded.current(), store.current());
        assert_eq!(
            reloaded
                .current()
                .geometry_for(r"\\.\display1")
                .map(|g| g.width),
            Some(420.0)
        );

        fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn corrupt_settings_fall_back_to_defaults() {
        let dir = temp_dir("corrupt");
        fs::create_dir_all(&dir).expect("create dir");
        let path = dir.join("settings.json");
        fs::write(&path, "{ not json").expect("write");

        let mut store = SettingsStore::new(&path);
        store.load();
        assert_eq!(store.current(), &AppSettings::default());

        fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn unknown_fields_and_null_maps_are_tolerated() {
        let parsed = parse_settings(
            r#"{
                "RetentionDays": 5,
                "FutureField": "ignored",
                "PanelGeometry": null,
                "Hotkeys": null
            }"#,
        )
        .expect("settings parse");

        assert_eq!(parsed.retention_days, 5);
        assert!(parsed.panel_geometry.is_empty());
        assert!(parsed.hotkeys.is_empty());
        assert_eq!(parsed.sensitive_ttl_minutes, 10);
        assert!(parsed.autostart);
    }
}
