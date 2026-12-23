use anyhow::Result;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

pub const APP_NAME: &str = "DeepVoice";
pub const BUNDLE_ID: &str = "com.deepvoice.app";
/// UI sentinel for the "unload after every dictation" choice in the idle
/// dropdown. The real setting is stored separately in `unload_after_each`.
pub const UNLOAD_AFTER_EACH: u64 = u64::MAX;
pub const DEFAULT_SMART_MODEL_ID: &str = "qwen3-4b-instruct-2507-q4_k_m";

pub fn data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("DEEPVOICE_DATA_DIR") {
        return PathBuf::from(dir);
    }
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into()));
    #[cfg(target_os = "macos")]
    {
        home.join("Library/Application Support/DeepVoice")
    }
    #[cfg(not(target_os = "macos"))]
    {
        std::env::var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| home.join(".config"))
            .join("deepvoice")
    }
}

pub fn models_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("DEEPVOICE_MODELS_DIR") {
        return PathBuf::from(dir);
    }
    // Requirement: downloaded models live in a hidden directory in $HOME, not
    // in Application Support. Settings and external language files stay in
    // the normal per-user application data directory.
    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into())).join(".deepvoice/models")
}

fn home_dir() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into()))
}

fn legacy_data_dir() -> PathBuf {
    let home = home_dir();
    #[cfg(target_os = "macos")]
    {
        home.join("Library/Application Support/GigaVoice")
    }
    #[cfg(not(target_os = "macos"))]
    {
        std::env::var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| home.join(".config"))
            .join("gigavoice")
    }
}

fn legacy_models_dir() -> PathBuf {
    home_dir().join(".gigavoice/models")
}

/// One-time migration from the old GigaVoice paths. The product was renamed to
/// DeepVoice; existing settings, dictionaries, custom languages and downloaded
/// models must keep working without asking the user to re-download ~420 MB.
/// Explicit DEEPVOICE_DATA_DIR / DEEPVOICE_MODELS_DIR test locations are never
/// touched by migration.
pub fn migrate_legacy_install() {
    if std::env::var_os("DEEPVOICE_DATA_DIR").is_some()
        || std::env::var_os("DEEPVOICE_MODELS_DIR").is_some()
    {
        return;
    }

    let new_data = data_dir();
    let old_data = legacy_data_dir();
    if !new_data.exists() && old_data.is_dir() {
        if let Some(parent) = new_data.parent() {
            let _ = fs::create_dir_all(parent);
        }
        match fs::rename(&old_data, &new_data) {
            Ok(()) => eprintln!(
                "DeepVoice: migrated settings {} -> {}",
                old_data.display(),
                new_data.display()
            ),
            Err(err) => eprintln!(
                "DeepVoice: could not migrate settings {} -> {}: {err}",
                old_data.display(),
                new_data.display()
            ),
        }
    }

    let new_models = models_dir();
    let old_models = legacy_models_dir();
    if !new_models.exists() && old_models.is_dir() {
        if let Some(parent) = new_models.parent() {
            let _ = fs::create_dir_all(parent);
        }
        match fs::rename(&old_models, &new_models) {
            Ok(()) => eprintln!(
                "DeepVoice: migrated models {} -> {}",
                old_models.display(),
                new_models.display()
            ),
            Err(err) => eprintln!(
                "DeepVoice: could not migrate models {} -> {}: {err}",
                old_models.display(),
                new_models.display()
            ),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DictionaryEntry {
    pub from: String,
    pub to: String,
}

/// One entry in the microphone priority list. `SystemDefault` follows the
/// current macOS input selection; concrete devices are addressed by their
/// stable CoreAudio UID rather than by a possibly duplicated display name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MicPreference {
    SystemDefault,
    Device { id: String, name: String },
}

impl MicPreference {
    pub fn display_name(&self) -> String {
        match self {
            Self::SystemDefault => crate::i18n::t("mic.system_default"),
            Self::Device { name, .. } => name.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputMode {
    /// Recording lasts only while the trigger is held. This is the default.
    #[default]
    Hold,
    /// Two quick presses start hands-free recording; one press finishes it.
    DoubleTap,
}

impl InputMode {
    pub fn title(self) -> String {
        crate::i18n::t(match self {
            Self::Hold => "mode.hold",
            Self::DoubleTap => "mode.double",
        })
    }

    pub fn hint(self) -> String {
        crate::i18n::t(match self {
            Self::Hold => "mode.hold.hint",
            Self::DoubleTap => "mode.double.hint",
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HotkeyId {
    LeftOption,
    #[cfg_attr(target_os = "macos", default)]
    RightOption,
    LeftControl,
    RightControl,
    LeftCommand,
    RightCommand,
    F9,
    F10,
    F11,
    F12,
    F13,
    F14,
    F15,
    F16,
    F17,
    F18,
    F19,
    F20,
    #[cfg_attr(target_os = "linux", default)]
    CtrlAltSpace,
    CtrlShiftSpace,
}

impl HotkeyId {
    pub const MAC_OPTIONS: [Self; 18] = [
        Self::RightOption,
        Self::LeftOption,
        Self::RightControl,
        Self::LeftControl,
        Self::RightCommand,
        Self::LeftCommand,
        Self::F9,
        Self::F10,
        Self::F11,
        Self::F12,
        Self::F13,
        Self::F14,
        Self::F15,
        Self::F16,
        Self::F17,
        Self::F18,
        Self::F19,
        Self::F20,
    ];
    pub const LINUX_OPTIONS: [Self; 14] = [
        Self::CtrlAltSpace,
        Self::CtrlShiftSpace,
        Self::F9,
        Self::F10,
        Self::F11,
        Self::F12,
        Self::F13,
        Self::F14,
        Self::F15,
        Self::F16,
        Self::F17,
        Self::F18,
        Self::F19,
        Self::F20,
    ];

    pub fn title(self) -> String {
        self.localized_title()
    }

    pub fn i18n_key(self) -> &'static str {
        match self {
            Self::LeftOption => "hotkey.left_option",
            Self::RightOption => "hotkey.right_option",
            Self::LeftControl => "hotkey.left_control",
            Self::RightControl => "hotkey.right_control",
            Self::LeftCommand => "hotkey.left_command",
            Self::RightCommand => "hotkey.right_command",
            Self::F9 => "hotkey.f9",
            Self::F10 => "hotkey.f10",
            Self::F11 => "hotkey.f11",
            Self::F12 => "hotkey.f12",
            Self::F13 => "hotkey.f13",
            Self::F14 => "hotkey.f14",
            Self::F15 => "hotkey.f15",
            Self::F16 => "hotkey.f16",
            Self::F17 => "hotkey.f17",
            Self::F18 => "hotkey.f18",
            Self::F19 => "hotkey.f19",
            Self::F20 => "hotkey.f20",
            Self::CtrlAltSpace => "hotkey.ctrl_alt_space",
            Self::CtrlShiftSpace => "hotkey.ctrl_shift_space",
        }
    }

    pub fn localized_title(self) -> String {
        crate::i18n::t(self.i18n_key())
    }

    /// macOS virtual key code.
    pub fn keycode(self) -> u16 {
        match self {
            Self::LeftOption => 58,
            Self::RightOption => 61,
            Self::LeftControl => 59,
            Self::RightControl => 62,
            Self::LeftCommand => 55,
            Self::RightCommand => 54,
            Self::F9 => 101,
            Self::F10 => 109,
            Self::F11 => 103,
            Self::F12 => 111,
            Self::F13 => 105,
            Self::F14 => 107,
            Self::F15 => 113,
            Self::F16 => 106,
            Self::F17 => 64,
            Self::F18 => 79,
            Self::F19 => 80,
            Self::F20 => 90,
            Self::CtrlAltSpace | Self::CtrlShiftSpace => 49, // Space; handled by combos on Linux
        }
    }

    pub fn is_modifier(self) -> bool {
        matches!(
            self,
            Self::LeftOption
                | Self::RightOption
                | Self::LeftControl
                | Self::RightControl
                | Self::LeftCommand
                | Self::RightCommand
        )
    }

    pub fn supported_on_macos(self) -> bool {
        Self::MAC_OPTIONS.contains(&self)
    }

    pub fn supported_on_linux(self) -> bool {
        Self::LINUX_OPTIONS.contains(&self)
    }

    /// Which CGEventFlags bit is set while this modifier is held.
    pub fn modifier_mask(self) -> Option<u64> {
        match self {
            Self::LeftOption | Self::RightOption => Some(1 << 19), // maskAlternate
            Self::LeftControl | Self::RightControl => Some(1 << 18), // maskControl
            Self::LeftCommand | Self::RightCommand => Some(1 << 20), // maskCommand
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub model_id: String,
    pub style_id: String,
    pub language: String,
    pub hotkey: HotkeyId,
    pub input_mode: InputMode,
    /// 0 means never unload. Default is 30 minutes of complete inactivity.
    pub idle_minutes: u64,
    /// Drop the engine as soon as every dictation finishes; the next start
    /// loads the model again. Takes precedence over `idle_minutes`.
    pub unload_after_each: bool,
    pub show_in_menu_bar: bool,
    pub show_in_dock: bool,
    /// Optional local-LLM cleanup after speech recognition.
    #[serde(default)]
    pub smart_enabled: bool,
    #[serde(default = "default_smart_model_id")]
    pub smart_model_id: String,
    /// Start DeepVoice at user login (LaunchAgent on macOS, XDG autostart on
    /// Linux). The login item itself is authoritative; this stores the choice
    /// shown in Settings and lets apply() recreate/remove the entry.
    pub autostart: bool,
    pub replacements: Vec<DictionaryEntry>,
    pub mic_priority: Vec<MicPreference>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            model_id: "gigaam-v3-e2e-rnnt".into(),
            style_id: "plain".into(),
            language: "auto".into(),
            hotkey: HotkeyId::RightOption,
            input_mode: InputMode::Hold,
            idle_minutes: 30,
            unload_after_each: false,
            show_in_menu_bar: true,
            show_in_dock: false,
            smart_enabled: false,
            smart_model_id: DEFAULT_SMART_MODEL_ID.into(),
            autostart: false,
            replacements: Vec::new(),
            mic_priority: vec![MicPreference::SystemDefault],
        }
    }
}

impl AppSettings {
    pub fn load() -> (Self, Option<String>) {
        let path = settings_path();
        match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Self>(&bytes) {
                Ok(settings) => (settings, None),
                Err(err) => (
                    Self::default(),
                    Some(crate::i18n::tf(
                        "error.settings_parse",
                        &[("detail", &err.to_string())],
                    )),
                ),
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => (Self::default(), None),
            Err(err) => (
                Self::default(),
                Some(crate::i18n::tf(
                    "error.settings_read",
                    &[("detail", &err.to_string())],
                )),
            ),
        }
    }

    pub fn save(&self) -> Result<()> {
        let path = settings_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let data = serde_json::to_vec_pretty(self)?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, data)?;
        fs::rename(&tmp, &path)?;
        Ok(())
    }

    /// User rules come first. The selected style's built-ins follow, so a user
    /// can always override a preset term without editing the preset.
    pub fn effective_replacements(&self, styles: &StyleCatalog) -> Vec<DictionaryEntry> {
        let mut merged = self.replacements.clone();
        if let Some(style) = styles.get(&self.style_id) {
            merged.extend(style.replacements.iter().cloned());
        }
        merged
    }
}

pub fn settings_path() -> PathBuf {
    data_dir().join("settings.json")
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelDefinition {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub directory: String,
    pub size_mb: u64,
    pub files: Vec<ModelFile>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelFile {
    pub name: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub url: String,
}

impl ModelDefinition {
    pub fn dir(&self) -> PathBuf {
        models_dir().join(&self.directory)
    }

    pub fn installed(&self) -> bool {
        self.files.iter().all(|file| self.dir().join(&file.name).is_file())
    }

    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|file| file.size_bytes).sum()
    }

    pub fn display_title(&self) -> String {
        if self.installed() {
            format!("{} — {}", self.name, self.summary)
        } else {
            format!("{} — {}", self.name, crate::i18n::t("model.not_installed"))
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ModelCatalog {
    pub models: Vec<ModelDefinition>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StyleDefinition {
    pub id: String,
    pub name: String,
    pub summary: String,
    #[serde(default)]
    pub replacements: Vec<DictionaryEntry>,
    #[serde(default)]
    pub hotwords: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StyleCatalog {
    pub styles: Vec<StyleDefinition>,
}

impl StyleCatalog {
    pub fn load() -> Self {
        let bytes = fs::read(data_dir().join("styles.json"))
            .unwrap_or_else(|_| include_bytes!("../resources/styles.json").to_vec());
        serde_json::from_slice(&bytes).unwrap_or_else(|err| {
            eprintln!("DeepVoice: invalid style catalog: {err}");
            serde_json::from_str(include_str!("../resources/styles.json"))
                .expect("bundled style catalog is valid")
        })
    }

    pub fn get(&self, id: &str) -> Option<&StyleDefinition> {
        self.styles.iter().find(|style| style.id == id)
    }

    pub fn selected_or_first(&self, id: &str) -> Option<&StyleDefinition> {
        self.get(id).or_else(|| self.styles.first())
    }
}

impl ModelCatalog {
    /// A user-editable catalog can live next to the model folders. Otherwise
    /// the catalog bundled into the app is used.
    pub fn load() -> Self {
        let user_catalog = models_dir().join("catalog.json");
        let bytes = fs::read(&user_catalog)
            .ok()
            .unwrap_or_else(|| include_bytes!("../resources/models.json").to_vec());
        serde_json::from_slice(&bytes).unwrap_or_else(|err| {
            eprintln!("DeepVoice: invalid model catalog: {err}");
            serde_json::from_str(include_str!("../resources/models.json"))
                .expect("bundled model catalog is valid")
        })
    }

    pub fn get(&self, id: &str) -> Option<&ModelDefinition> {
        self.models.iter().find(|model| model.id == id)
    }

    pub fn selected_or_first(&self, id: &str) -> Option<&ModelDefinition> {
        self.get(id).or_else(|| self.models.first())
    }

    /// Post-processing (Smart) LLM catalog. A user-editable override lives at
    /// ~/.deepvoice/models/postprocess_catalog.json, mirroring ModelCatalog.
    pub fn load_postprocess() -> Self {
        let user_catalog = models_dir().join("postprocess_catalog.json");
        let bytes = fs::read(&user_catalog)
            .unwrap_or_else(|_| include_bytes!("../resources/postprocess_models.json").to_vec());
        serde_json::from_slice(&bytes).unwrap_or_else(|err| {
            eprintln!("DeepVoice: invalid post-processing model catalog: {err}");
            serde_json::from_str(include_str!("../resources/postprocess_models.json"))
                .expect("bundled post-processing model catalog is valid")
        })
    }
}

fn default_smart_model_id() -> String {
    DEFAULT_SMART_MODEL_ID.into()
}

/// Parse the simple, human-friendly dictionary editor format:
/// One rule per line: `how it sounds = how to write it`; `#` starts a comment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DictionaryError {
    MissingEquals(usize),
    EmptyFrom(usize),
    EmptyTo(usize),
}

impl DictionaryError {
    pub fn line(&self) -> usize {
        match self {
            Self::MissingEquals(line) | Self::EmptyFrom(line) | Self::EmptyTo(line) => *line,
        }
    }
}

pub fn parse_dictionary_text(text: &str) -> Result<Vec<DictionaryEntry>, DictionaryError> {
    let mut entries = Vec::new();
    for (index, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((from, to)) = line.split_once('=') else {
            return Err(DictionaryError::MissingEquals(index + 1));
        };
        let from = from.trim();
        let to = to.trim();
        if from.is_empty() {
            return Err(DictionaryError::EmptyFrom(index + 1));
        }
        if to.is_empty() {
            return Err(DictionaryError::EmptyTo(index + 1));
        }
        entries.push(DictionaryEntry {
            from: from.to_string(),
            to: to.to_string(),
        });
    }
    Ok(entries)
}

pub fn format_dictionary_text(entries: &[DictionaryEntry]) -> String {
    entries
        .iter()
        .map(|entry| format!("{} = {}", entry.from, entry.to))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whole-word/phrase, case-insensitive replacements. Longer phrases win.
/// Replacement text is inserted literally (so `$1` or backslashes are safe).
pub fn apply_dictionary(text: &str, entries: &[DictionaryEntry]) -> String {
    let mut usable: Vec<&DictionaryEntry> = entries
        .iter()
        .filter(|entry| !entry.from.trim().is_empty())
        .collect();
    if usable.is_empty() || text.is_empty() {
        return text.to_string();
    }
    usable.sort_by_key(|entry| std::cmp::Reverse(entry.from.chars().count()));
    let alternation = usable
        .iter()
        .map(|entry| regex::escape(entry.from.trim()))
        .collect::<Vec<_>>()
        .join("|");
    let pattern = format!(r"(?i)\b(?:{alternation})\b");
    let Ok(regex) = Regex::new(&pattern) else {
        return text.to_string();
    };
    regex
        .replace_all(text, |caps: &regex::Captures<'_>| {
            let hit = caps.get(0).map(|m| m.as_str()).unwrap_or_default();
            // The alternation is ordered longest-first. For equal-length,
            // differently cased rules, pick the first rule that matches.
            for entry in &usable {
                if word_eq(hit, entry.from.trim()) {
                    return entry.to.clone();
                }
            }
            hit.to_string()
        })
        .into_owned()
}

fn word_eq(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(from: &str, to: &str) -> DictionaryEntry {
        DictionaryEntry {
            from: from.into(),
            to: to.into(),
        }
    }

    #[test]
    fn dictionary_is_whole_word_case_insensitive_and_literal() {
        let entries = vec![
            e("гига ам", "GigaAM"),
            e("вася", "$1\\Вася"),
            e("код", "код «Пример»"),
        ];
        assert_eq!(
            apply_dictionary("ГИГА АМ, гига ам! Вася и вася написали код.", &entries),
            "GigaAM, GigaAM! $1\\Вася и $1\\Вася написали код «Пример»."
        );
        assert_eq!(apply_dictionary("гига аминь", &entries), "гига аминь");
    }

    #[test]
    fn dictionary_prefers_longest_phrase() {
        let entries = vec![e("гига", "1"), e("гига ам", "2")];
        assert_eq!(apply_dictionary("гига ам и гига", &entries), "2 и 1");
    }

    #[test]
    fn dictionary_text_roundtrip_and_errors() {
        let text = "# комментарий\nгига ам = GigaAM\n\n вася=Василий \n";
        let parsed = parse_dictionary_text(text).unwrap();
        assert_eq!(parsed, vec![e("гига ам", "GigaAM"), e("вася", "Василий")]);
        assert_eq!(
            format_dictionary_text(&parsed),
            "гига ам = GigaAM\nвася = Василий"
        );
        assert!(parse_dictionary_text("гига ам GigaAM").is_err());
        assert!(parse_dictionary_text("= значение").is_err());
        assert!(parse_dictionary_text("слово =").is_err());
    }

    #[test]
    fn defaults_match_requested_ux() {
        let settings = AppSettings::default();
        assert_eq!(settings.style_id, "plain");
        assert_eq!(settings.hotkey, HotkeyId::RightOption);
        assert_eq!(settings.input_mode, InputMode::Hold);
        assert_eq!(settings.idle_minutes, 30);
        assert_eq!(
            settings.mic_priority,
            vec![MicPreference::SystemDefault]
        );
    }

    #[test]
    fn hotkey_keycodes_are_unique() {
        let mut codes: Vec<_> = HotkeyId::MAC_OPTIONS.iter().map(|h| h.keycode()).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), HotkeyId::MAC_OPTIONS.len());
    }

    #[test]
    fn bundled_it_style_turns_transliterations_into_tech_terms() {
        let styles = StyleCatalog::load();
        let it = styles.get("it").expect("IT style exists");
        let settings = AppSettings {
            style_id: it.id.clone(),
            replacements: vec![e("докер", "my-docker")],
            ..AppSettings::default()
        };
        let merged = settings.effective_replacements(&styles);
        assert_eq!(
            apply_dictionary(
                "Подними докер и кубернетис, открой гитхаб. Тайпскрипт и реакт.",
                &merged
            ),
            "Подними my-docker и Kubernetes, открой GitHub. TypeScript и React."
        );
        assert!(it.hotwords.len() <= 64);
        let mut hot = std::collections::HashSet::new();
        for term in &it.hotwords {
            assert!(hot.insert(term.to_lowercase()), "duplicate hotword: {term}");
        }
    }
}
