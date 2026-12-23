//! Tiny, dependency-free resource localization.
//!
//! Every visible string is addressed by a stable key. Russian and English are
//! bundled from `resources/i18n/<code>.json`; additional languages can be
//! dropped into `~/Library/Application Support/DeepVoice/i18n/<code>.json`
//! (with a `_language_name` key) and appear in Settings without recompiling.
//! Missing keys fall back to English, then to the key itself.

use serde_json::Value;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

#[derive(Debug, Clone)]
struct Language {
    code: String,
    name: String,
    strings: HashMap<String, String>,
}

#[derive(Debug, Default)]
struct Catalog {
    languages: BTreeMap<String, Language>,
}

static CATALOG: OnceLock<Catalog> = OnceLock::new();
thread_local! {
    static CURRENT: RefCell<String> = const { RefCell::new(String::new()) };
}

fn parse_language(code: &str, bytes: &[u8]) -> Option<Language> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    let object = value.as_object()?;
    let mut strings = HashMap::new();
    let mut name = code.to_string();
    for (key, value) in object {
        if key == "_language_name" {
            if let Some(text) = value.as_str() {
                name = text.to_string();
            }
        } else if let Some(text) = value.as_str() {
            strings.insert(key.clone(), text.to_string());
        }
    }
    Some(Language {
        code: code.to_string(),
        name,
        strings,
    })
}

fn load_catalog() -> Catalog {
    let mut catalog = Catalog::default();
    let bundled = [
        ("ru", include_bytes!("../resources/i18n/ru.json").as_slice()),
        ("en", include_bytes!("../resources/i18n/en.json").as_slice()),
    ];
    for (code, bytes) in bundled {
        if let Some(language) = parse_language(code, bytes) {
            catalog.languages.insert(code.to_string(), language);
        }
    }
    let external = crate::settings::data_dir().join("i18n");
    if let Ok(entries) = std::fs::read_dir(external) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                continue;
            }
            let Some(code) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            if let Some(language) = parse_language(code, &bytes) {
                catalog.languages.insert(code.to_string(), language);
            } else {
                eprintln!("DeepVoice: ignoring invalid language file {}", path.display());
            }
        }
    }
    catalog
}

fn catalog() -> &'static Catalog {
    CATALOG.get_or_init(load_catalog)
}

/// Human language name for the system's preferred UI language.
fn system_language_code() -> String {
    #[cfg(target_os = "macos")]
    {
        let languages = objc2_foundation::NSLocale::preferredLanguages();
        for language in languages.iter() {
            let code = language.to_string().to_lowercase();
            let prefix = code.split(['-', '_']).next().unwrap_or("en");
            if catalog().languages.contains_key(prefix) {
                return prefix.to_string();
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let raw = std::env::var("LC_ALL")
            .or_else(|_| std::env::var("LC_MESSAGES"))
            .or_else(|_| std::env::var("LANG"))
            .unwrap_or_else(|_| "en_US.UTF-8".into())
            .to_lowercase();
        let prefix = raw.split(['.', '@', '_', '-']).next().unwrap_or("en");
        if catalog().languages.contains_key(prefix) {
            return prefix.to_string();
        }
    }
    "en".to_string()
}

pub fn resolve_language(setting: &str) -> String {
    if setting != "auto" && catalog().languages.contains_key(setting) {
        return setting.to_string();
    }
    system_language_code()
}

pub fn set_current(code: &str) {
    CURRENT.with(|current| *current.borrow_mut() = code.to_string());
}

pub fn current() -> String {
    CURRENT.with(|current| current.borrow().clone())
}

pub fn available_languages() -> Vec<(String, String)> {
    catalog()
        .languages
        .values()
        .map(|language| (language.code.clone(), language.name.clone()))
        .collect()
}

pub fn language_name(code: &str) -> String {
    catalog()
        .languages
        .get(code)
        .map(|language| language.name.clone())
        .unwrap_or_else(|| code.to_string())
}

pub fn t(key: &str) -> String {
    let code = current();
    lookup(&code, key)
        .or_else(|| lookup("en", key))
        .unwrap_or_else(|| key.to_string())
}

pub fn tf(key: &str, args: &[(&str, &str)]) -> String {
    let mut text = t(key);
    for (name, value) in args {
        text = text.replace(&format!("{{{name}}}"), value);
    }
    text
}

fn lookup(code: &str, key: &str) -> Option<String> {
    catalog()
        .languages
        .get(code)
        .and_then(|language| language.strings.get(key))
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_locales_have_the_same_keys() {
        let catalog = catalog();
        let ru = &catalog.languages["ru"].strings;
        let en = &catalog.languages["en"].strings;
        let missing_ru: Vec<_> = en.keys().filter(|key| !ru.contains_key(*key)).collect();
        let missing_en: Vec<_> = ru.keys().filter(|key| !en.contains_key(*key)).collect();
        assert!(missing_ru.is_empty(), "missing in ru: {missing_ru:?}");
        assert!(missing_en.is_empty(), "missing in en: {missing_en:?}");
        assert!(ru.len() > 40);
    }

    #[test]
    fn formatting_and_fallback_work() {
        set_current("ru");
        assert!(tf("mic.active", &[("name", "USB Mic")]).contains("USB Mic"));
        set_current("does-not-exist");
        assert_eq!(t("hud.listening"), "Speak…");
    }
}
