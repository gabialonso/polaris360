/* =============================================================================================
 * Spanish and English
 * ---------------------------------------------------------------------------------------------
 * The code uses English texts as keys; the Spanish is in
 * `locales/es/LC_MESSAGES/polaris-ui.po`, the same file Slint reads for `@tr`. Slint texts
 * change at once, the ones made in Rust on the next refresh.
 * =========================================================================================== */

use std::collections::HashMap;
use std::sync::{
    OnceLock,
    atomic::{AtomicBool, Ordering},
};

const SPANISH: &str = include_str!("../locales/es/LC_MESSAGES/polaris-ui.po");

static SPANISH_ON: AtomicBool = AtomicBool::new(true);
static SPANISH_TEXTS: OnceLock<HashMap<String, String>> = OnceLock::new();

pub fn select(language: &str) -> Result<(), slint::SelectBundledTranslationError> {
    SPANISH_ON.store(language == "es", Ordering::Relaxed);
    slint::select_bundled_translation(language)
}

pub fn t(english: &'static str) -> &'static str {
    if !SPANISH_ON.load(Ordering::Relaxed) {
        return english;
    }
    let texts = SPANISH_TEXTS.get_or_init(|| parse(SPANISH));
    texts.get(english).map_or(english, String::as_str)
}

pub fn fill(english: &'static str, args: &[&dyn std::fmt::Display]) -> String {
    args.iter().fold(t(english).to_string(), |text, arg| {
        text.replacen("{}", &arg.to_string(), 1)
    })
}

fn parse(po: &str) -> HashMap<String, String> {
    let (mut key, mut texts) = (String::new(), HashMap::new());
    for line in po.lines() {
        if let Some(id) = line.strip_prefix("msgid ") {
            key = unquote(id);
        } else if let Some(text) = line.strip_prefix("msgstr ") {
            let text = unquote(text);
            if !text.is_empty() {
                texts.insert(std::mem::take(&mut key), text);
            }
        }
    }
    texts
}

fn unquote(text: &str) -> String {
    text.trim().trim_matches('"').replace("\\\"", "\"")
}

/* =============================================================================================
 * Tests
 * ---------------------------------------------------------------------------------------------
 * Every text needs its translation, with the same outer spaces, which join it to a number.
 * =========================================================================================== */

#[cfg(test)]
mod tests {
    #[test]
    fn reads_the_spanish_file() {
        let texts = super::parse(super::SPANISH);
        assert_eq!(
            texts.get("Copy to USB").map(String::as_str),
            Some("Copiar al USB")
        );
        assert_eq!(texts.get("Eject").map(String::as_str), Some("Expulsar"));
        assert!(!texts.contains_key(""), "the header is not a text");
    }

    #[test]
    fn every_text_has_a_translation() {
        let texts = super::parse(super::SPANISH);
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut missing = Vec::new();
        for entry in ["src", "ui"]
            .map(|dir| root.join(dir).read_dir().unwrap())
            .into_iter()
            .flatten()
        {
            let path = entry.unwrap().path();
            if path.is_dir() || path.ends_with("i18n.rs") {
                continue;
            }
            let code = std::fs::read_to_string(&path).unwrap();
            for start in ["@tr(", " t(", "(t(", "::t(", "fill("] {
                for rest in code.split(start).skip(1) {
                    let Some(rest) = rest.trim_start().strip_prefix('"') else {
                        continue;
                    };
                    let key = rest.split('"').next().unwrap();
                    let ends = |text: &str| (text.starts_with(' '), text.ends_with(' '));
                    if texts.get(key).is_none_or(|text| ends(text) != ends(key)) {
                        missing.push(key.to_string());
                    }
                }
            }
        }
        assert!(missing.is_empty(), "{missing:?}");
    }
}
