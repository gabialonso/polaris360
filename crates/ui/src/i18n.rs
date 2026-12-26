//! Spanish and English. The code uses English texts as keys; the Spanish is in
//! `locales/es/LC_MESSAGES/polaris-ui.po`, the same file Slint reads for `@tr`.

use std::collections::HashMap;
use std::sync::{
    OnceLock,
    atomic::{AtomicBool, Ordering},
};

const SPANISH: &str = include_str!("../locales/es/LC_MESSAGES/polaris-ui.po");

static SPANISH_ON: AtomicBool = AtomicBool::new(true);
static SPANISH_TEXTS: OnceLock<HashMap<String, String>> = OnceLock::new();

/// Selects "es" or "en". Slint texts change at once; texts made in Rust change on the next refresh.
pub fn select(language: &str) -> Result<(), slint::SelectBundledTranslationError> {
    SPANISH_ON.store(language == "es", Ordering::Relaxed);
    slint::select_bundled_translation(language)
}

/// The text for an English key in the selected language. Keys are literals, so the text lives as long as the program.
pub fn t(english: &'static str) -> &'static str {
    if !SPANISH_ON.load(Ordering::Relaxed) {
        return english;
    }
    let texts = SPANISH_TEXTS.get_or_init(|| parse(SPANISH));
    texts.get(english).map_or(english, String::as_str)
}

/// `t` with each `{}` replaced, in order, by the arguments.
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
}
