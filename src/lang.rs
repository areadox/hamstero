//! Sprache der Oberfläche. Die Seiten übersetzt schon `build.rs`, hier geht es um Meldungen und Namen aus dem Programm.
//! Sie gilt für das ganze Tool, denn auch Item-Namen kommen in dieser Sprache.
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::LazyLock;

/// 0: noch nicht gewählt, 1: Deutsch, 2: Englisch
static NOW: AtomicU8 = AtomicU8::new(0);
const FILE: &str = "sprache.json";

pub fn english() -> bool {
    NOW.load(Ordering::Relaxed) == 2
}
pub fn code() -> &'static str {
    if english() { "en" } else { "de" }
}
/// Name in der eingestellten Sprache aus einem Feld der statischen Daten
pub fn name(v: &Value) -> Option<&str> {
    let (a, b) = if english() { ("en", "de") } else { ("de", "en") };
    v[a].as_str().or(v[b].as_str()).or(v.as_str())
}

/// Beim Start. Wer das Tool schon vor der Sprachwahl benutzt hat, bleibt bei Deutsch.
pub fn open(data: &Path) {
    let saved = std::fs::read(data.join(FILE)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    NOW.store(match saved.as_ref().and_then(|v| v["lang"].as_str()) {
        Some("en") => 2,
        Some(_) => 1,
        None if data.join("config.json").exists() => 1,
        None => 0,
    }, Ordering::Relaxed);
}
pub fn set(data: &Path, english: bool) -> std::io::Result<()> {
    std::fs::create_dir_all(data)?;
    crate::platform::write_private(&data.join(FILE), json!({"lang": if english { "en" } else { "de" }}).to_string().as_bytes())?;
    NOW.store(if english { 2 } else { 1 }, Ordering::Relaxed);
    Ok(())
}
/// Beim ersten Aufruf entscheidet die bevorzugte Sprache des Browsers.
pub fn first(data: &Path, accept: &str) {
    if NOW.load(Ordering::Relaxed) == 0 && !accept.trim().is_empty() {
        let _ = set(data, !accept.trim().to_lowercase().starts_with("de"));
    }
}

/// Text mit eingesetzten Werten: die festen Teile, dazwischen je ein Wert, und die Übersetzung
struct Pattern {
    fixed: Vec<&'static str>,
    english: &'static str,
}
struct Words {
    exact: HashMap<&'static str, &'static str>,
    patterns: Vec<Pattern>,
}
static WORDS: LazyLock<Words> = LazyLock::new(|| {
    let mut w = Words { exact: HashMap::new(), patterns: vec![] };
    for (german, english) in include_str!(concat!(env!("OUT_DIR"), "/server.tsv")).lines().filter_map(|l| l.split_once('\t')) {
        if german.contains('{') {
            w.patterns.push(Pattern { fixed: german.split('{').enumerate().map(|(i, p)| if i == 0 { p } else { &p[p.find('}').unwrap() + 1..] }).collect(), english });
        } else {
            w.exact.insert(german, english);
        }
    }
    // Der genaueste Text zuerst
    w.patterns.sort_by_key(|p| std::cmp::Reverse(p.fixed.iter().map(|f| f.len()).sum::<usize>()));
    w
});
impl Pattern {
    fn values<'a>(&self, text: &'a str) -> Option<Vec<&'a str>> {
        let mut rest = text.strip_prefix(self.fixed[0])?;
        let mut out = vec![];
        for (i, f) in self.fixed.iter().enumerate().skip(1) {
            let end = if i + 1 == self.fixed.len() { rest.strip_suffix(f)?.len() } else { rest.find(f)? };
            out.push(&rest[..end]);
            rest = &rest[end + f.len()..];
        }
        Some(out)
    }
}
fn english_of(text: &str) -> Option<String> {
    if let Some(t) = WORDS.exact.get(text) {
        return Some(t.to_string());
    }
    WORDS.patterns.iter().find_map(|p| {
        let values = p.values(text)?;
        let mut out = String::new();
        for (i, part) in p.english.split('{').enumerate() {
            match part.split_once('}').filter(|_| i > 0) {
                Some((n, after)) => {
                    let v = values.get(n.parse::<usize>().ok()?)?;
                    out.push_str(&english_of(v).unwrap_or_else(|| v.to_string()));
                    out.push_str(after);
                }
                None => out.push_str(part),
            }
        }
        Some(out)
    })
}
/// Meldung in der eingestellten Sprache
pub fn say(text: String) -> String {
    if english() { english_of(&text).unwrap_or(text) } else { text }
}
/// Übersetzt alle Texte einer Antwort. Was nicht im Wörterbuch steht, etwa eigene Namen, bleibt.
pub fn answer(mut v: Value) -> Value {
    fn walk(v: &mut Value) {
        match v {
            Value::String(s) => if let Some(t) = english_of(s) { *s = t },
            Value::Array(a) => a.iter_mut().for_each(walk),
            Value::Object(o) => o.values_mut().for_each(walk),
            _ => {}
        }
    }
    if english() {
        walk(&mut v);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn everything_is_translated() {
        let missing = include_str!(concat!(env!("OUT_DIR"), "/fehlt.txt"));
        assert!(missing.is_empty(), "Diese Texte fehlen in src/englisch.tsv (Text, Tabulator, Englisch, oder = wenn er bleibt):\n{missing}");
        let unused = include_str!(concat!(env!("OUT_DIR"), "/unbenutzt.txt"));
        assert!(unused.is_empty(), "Diese Zeilen in src/englisch.tsv braucht niemand mehr:\n{unused}");
    }
    #[test]
    fn messages() {
        let t = |s: &str| english_of(s);
        assert_eq!(t("Nicht erlaubt.").unwrap(), "Not allowed.");
        assert_eq!(t("Port 8635 auf 0.0.0.0 lässt sich nicht öffnen: belegt").unwrap(), "Port 8635 on 0.0.0.0 cannot be opened: belegt");
        // Ein Wert, der selbst eine Meldung ist
        assert_eq!(t("Diese Datei lässt sich nicht einspielen: Sie ist beschädigt. Es wurde nichts geändert.").unwrap(), "This file cannot be restored: It is damaged. Nothing was changed.");
        assert_eq!(t("Der Preis liegt 12 % unter dem üblichen").unwrap(), "The price is 12 % below the usual price");
        assert!(t("Rifter").is_none() && t("Meine Kiste").is_none() && t("").is_none());
    }
}
