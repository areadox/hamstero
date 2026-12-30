//! Baut die englischen Seiten. Quelle bleibt die deutsche Oberfläche, übersetzt wird mit `src/englisch.tsv`.
//! Je Zeile: deutscher Text, Tabulator, englischer Text. `=` heißt: bleibt, wie es ist.
//! Eingesetzte Werte heißen im Text {0}, {1} … und dürfen im Englischen anders stehen.
//! Was fehlt, bleibt deutsch und steht in `fehlt.txt`. `cargo test` zeigt es an.
use std::collections::{BTreeSet, HashMap};
use std::{env, fs, path::Path};

struct Book {
    words: HashMap<String, String>,
    missing: BTreeSet<String>,
    used: BTreeSet<String>,
    /// Texte aus dem Programm selbst, sie werden erst beim Antworten übersetzt
    server: BTreeSet<String>,
}
impl Book {
    /// Übersetzung, None wenn der Text bleibt
    fn get(&mut self, key: &str, text: bool) -> Option<String> {
        match self.words.get(key) {
            Some(v) => {
                self.used.insert(key.into());
                (v != "=").then(|| v.clone())
            }
            None => {
                if !key.contains('\n') && (text || looks_like_text(key)) {
                    self.missing.insert(key.into());
                }
                None
            }
        }
    }
}

/// Sieht ein Text im Programm nach etwas aus, das jemand liest? Lieber einer zu viel, der steht dann mit = in der Liste.
fn looks_like_text(s: &str) -> bool {
    let bare = drop_marks(s);
    let word = |w: &str| w.chars().filter(|c| c.is_alphabetic()).count() >= 2;
    if !word(&bare) {
        return false;
    }
    if bare.chars().any(|c| "äöüÄÖÜß„“…×".contains(c)) {
        return true;
    }
    // Adressen, CSS, Kennungen und Datenbankbefehle
    if !bare.starts_with(". ") && ["#", ".", "/", "http", "SELECT ", "INSERT ", "DELETE FROM ", "UPDATE ", "PRAGMA ", "VACUUM ", "stroke:", "fill:", "display:", "typeof(", "[data-", "[href", "input,", "button,"].iter().any(|p| bare.starts_with(p)) {
        return false;
    }
    let t = bare.trim();
    if t.len() < bare.len() {
        return true;
    }
    t.contains(' ') || t.chars().next().is_some_and(char::is_uppercase) && t.chars().any(char::is_lowercase) && t.chars().all(|c| c.is_alphabetic() || "./:,-".contains(c))
}
/// Entfernt {0}, {1} …
fn drop_marks(s: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in s.chars() {
        match c {
            '{' => inside = true,
            '}' => inside = false,
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    out
}

/// Setzt {0}, {1} … ein.
fn fill(text: &str, parts: &[String]) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let end = rest[i..].find('}').map_or(rest.len(), |e| i + e);
        match rest.get(i + 1..end).and_then(|n| n.parse::<usize>().ok()).and_then(|n| parts.get(n)) {
            Some(p) => out.push_str(p),
            None => panic!("Unbekannte Stelle in der Übersetzung: {text}"),
        }
        rest = &rest[end + 1..];
    }
    out + rest
}
fn escape(text: &str, quote: char) -> String {
    let mut out = String::new();
    let mut before = ' ';
    for c in text.chars() {
        if c == quote && before != '\\' {
            out.push('\\');
        }
        out.push(c);
        before = c;
    }
    out
}

struct Script<'a> {
    s: &'a [char],
    i: usize,
    book: &'a mut Book,
}
impl Script<'_> {
    fn at(&self, n: usize) -> char {
        self.s.get(self.i + n).copied().unwrap_or('\0')
    }
    /// Kopiert Programmtext bis zum Ende oder bis zur schließenden Klammer und übersetzt die Texte darin.
    fn code(&mut self, inner: bool) -> String {
        let mut out = String::new();
        // Letzter Programmtext, um einen regulären Ausdruck vom Teilen zu unterscheiden
        let mut last = String::new();
        while self.i < self.s.len() {
            let c = self.at(0);
            match c {
                '}' if inner => return out,
                '{' => {
                    self.i += 1;
                    let body = self.code(true);
                    self.i += 1;
                    out.push_str(&format!("{{{body}}}"));
                    last = "}".into();
                }
                '/' if self.at(1) == '/' => {
                    while self.i < self.s.len() && self.at(0) != '\n' {
                        out.push(self.at(0));
                        self.i += 1;
                    }
                }
                '\'' | '"' => {
                    out.push_str(&self.plain(c));
                    last = "x".into();
                }
                '`' => {
                    out.push_str(&self.template());
                    last = "x".into();
                }
                '/' if !last.ends_with(|c: char| c.is_alphanumeric() || "_$)]}".contains(c)) || last.ends_with("return") => {
                    let mut class = false;
                    out.push('/');
                    self.i += 1;
                    while class || self.at(0) != '/' {
                        match self.at(0) {
                            '\\' => {
                                out.push('\\');
                                self.i += 1;
                            }
                            '[' => class = true,
                            ']' => class = false,
                            '\0' => panic!("Regulärer Ausdruck ohne Ende"),
                            _ => {}
                        }
                        out.push(self.at(0));
                        self.i += 1;
                    }
                    out.push('/');
                    self.i += 1;
                    last = "x".into();
                }
                _ => {
                    out.push(c);
                    if !c.is_whitespace() {
                        last.push(c);
                    }
                    if last.len() > 40 {
                        last = last.chars().rev().take(10).collect::<Vec<_>>().into_iter().rev().collect();
                    }
                    self.i += 1;
                }
            }
        }
        out
    }
    fn plain(&mut self, quote: char) -> String {
        let mut raw = String::new();
        self.i += 1;
        while self.at(0) != quote {
            if self.at(0) == '\\' {
                raw.push('\\');
                self.i += 1;
            }
            assert!(self.at(0) != '\0', "Text ohne Ende");
            raw.push(self.at(0));
            self.i += 1;
        }
        self.i += 1;
        let text = self.book.get(&raw, false).map_or(raw, |t| escape(&t, quote));
        format!("{quote}{text}{quote}")
    }
    fn template(&mut self) -> String {
        let (mut key, mut parts) = (String::new(), vec![]);
        self.i += 1;
        while self.at(0) != '`' {
            assert!(self.at(0) != '\0', "Text ohne Ende");
            if self.at(0) == '$' && self.at(1) == '{' {
                self.i += 2;
                let body = self.code(true);
                key.push_str(&format!("{{{}}}", parts.len()));
                parts.push(format!("${{{body}}}"));
            } else {
                if self.at(0) == '\\' {
                    key.push('\\');
                    self.i += 1;
                }
                key.push(self.at(0));
            }
            self.i += 1;
        }
        self.i += 1;
        let text = self.book.get(&key, false).map_or(key, |t| escape(&t, '`'));
        format!("`{}`", fill(&text, &parts))
    }
}

/// Übersetzt die Texte zwischen den Tags und die Attribute, die jemand liest.
fn markup(s: &str, book: &mut Book) -> String {
    let mut out = String::new();
    let mut rest = s;
    while !rest.is_empty() {
        let start = rest.find('<').unwrap_or(rest.len());
        let text = &rest[..start];
        let bare = text.trim();
        match (bare.chars().any(char::is_alphabetic)).then(|| book.get(bare, true)).flatten() {
            Some(t) => out.push_str(&text.replacen(bare, &t, 1)),
            None => out.push_str(text),
        }
        rest = &rest[start..];
        let end = rest.find('>').map_or(rest.len(), |e| e + 1);
        let mut tag = rest[..end].to_string();
        for a in ["placeholder=\"", "aria-label=\"", "title=\""] {
            if let Some(i) = tag.find(a).map(|i| i + a.len()) {
                let e = i + tag[i..].find('"').unwrap();
                if let Some(t) = book.get(&tag[i..e].to_string(), true) {
                    tag.replace_range(i..e, &t.replace('"', "&quot;"));
                }
            }
        }
        out.push_str(&tag);
        rest = &rest[end..];
    }
    out
}
fn page(s: &str, book: &mut Book) -> String {
    let s = s.replace("\r\n", "\n");
    let mut out = String::new();
    let mut rest = s.as_str();
    // <style> und <script> haben eigene Regeln
    loop {
        let next = ["<style>", "<script>"].iter().filter_map(|t| rest.find(t).map(|i| (i, *t))).min();
        let Some((i, tag)) = next else { break };
        out.push_str(&markup(&rest[..i], book));
        let close = tag.replace('<', "</");
        let end = rest[i..].find(&close).expect("Tag ohne Ende") + i;
        let body = &rest[i + tag.len()..end];
        out.push_str(tag);
        if tag == "<script>" {
            let chars: Vec<char> = body.chars().collect();
            out.push_str(&Script { s: &chars, i: 0, book }.code(false));
        } else {
            out.push_str(body);
        }
        out.push_str(&close);
        rest = &rest[end + close.len()..];
    }
    out.push_str(&markup(rest, book));
    // Viele Wörter stehen auch mitten im Satz, als Beschriftung beginnen sie groß.
    out.replacen("<html lang=\"de\"", "<html lang=\"en\"", 1)
        .replacen("</style>", "th::first-letter,dt::first-letter,dd::first-letter{text-transform:uppercase}</style>", 1)
}

/// Texte in einer Rust-Datei, ohne Tests und Kommentare. {name:.0} wird zu {0}, {1} …
fn messages(s: &str, book: &mut Book) {
    let s: Vec<char> = s.replace('\r', "").split("\nmod tests {").next().unwrap().lines()
        .filter(|l| !l.trim_start().starts_with("//") && !l.trim_start().starts_with("#[")).collect::<Vec<_>>().join("\n").chars().collect();
    let mut i = 0;
    while i < s.len() {
        match s[i] {
            '/' if s.get(i + 1) == Some(&'/') => while i < s.len() && s[i] != '\n' { i += 1 },
            '\'' if s.get(i + 2) == Some(&'\'') => i += 3,
            '\'' if s.get(i + 1) == Some(&'\\') && s.get(i + 3) == Some(&'\'') => i += 4,
            '"' => {
                let raw = i > 0 && (s[i - 1] == 'r' || s[i - 1] == '#');
                let hash = i > 0 && s[i - 1] == '#';
                let mut text = String::new();
                i += 1;
                while i < s.len() && !(s[i] == '"' && (!hash || s.get(i + 1) == Some(&'#'))) {
                    if s[i] == '\\' && !raw {
                        i += 1;
                    }
                    text.push(if s[i] == 'n' && s[i - 1] == '\\' && !raw { '\n' } else { s[i] });
                    i += 1;
                }
                i += 1;
                if !raw {
                    let (mut key, mut n, mut inside) = (String::new(), 0, false);
                    for c in text.chars() {
                        match c {
                            '{' => {
                                inside = true;
                                key.push_str(&format!("{{{n}}}"));
                                n += 1;
                            }
                            '}' => inside = false,
                            _ if !inside => key.push(c),
                            _ => {}
                        }
                    }
                    if book.get(&key, false).is_some() {
                        book.server.insert(key);
                    }
                }
            }
            _ => i += 1,
        }
    }
}

fn main() {
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=EVE_CLIENT_ID");
    println!("cargo:rerun-if-env-changed=EVE_CONTACT");
    let out = env::var("OUT_DIR").unwrap();
    let words = fs::read_to_string("src/englisch.tsv").unwrap().lines().filter(|l| !l.is_empty())
        .map(|l| l.split_once('\t').unwrap_or_else(|| panic!("Zeile ohne Tabulator in englisch.tsv: {l}")))
        .map(|(a, b)| (a.to_string(), b.to_string())).collect();
    let mut book = Book { words, missing: BTreeSet::new(), used: BTreeSet::new(), server: BTreeSet::new() };
    for name in ["index", "login", "callback"] {
        let html = fs::read_to_string(format!("src/{name}.html")).unwrap();
        fs::write(Path::new(&out).join(format!("{name}.en.html")), page(&html, &mut book)).unwrap();
    }
    for dir in ["src", "src/market"] {
        let mut files: Vec<_> = fs::read_dir(dir).unwrap().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "rs")).collect();
        files.sort();
        for f in files {
            messages(&fs::read_to_string(f).unwrap(), &mut book);
        }
    }
    let server: String = book.server.iter().map(|k| format!("{k}\t{}\n", book.words[k])).collect();
    fs::write(Path::new(&out).join("server.tsv"), server).unwrap();
    let list = |s: Vec<&String>| s.iter().map(|x| format!("{x}\n")).collect::<String>();
    fs::write(Path::new(&out).join("fehlt.txt"), list(book.missing.iter().collect())).unwrap();
    fs::write(Path::new(&out).join("unbenutzt.txt"), list(book.words.keys().filter(|k| !book.used.contains(*k)).collect())).unwrap();
    if !book.missing.is_empty() {
        println!("cargo:warning={} Texte haben noch keine englische Übersetzung in src/englisch.tsv, `cargo test` listet sie auf.", book.missing.len());
    }
}
