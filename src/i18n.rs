//! Języki programu. Tekst w kodzie jest angielski i służy jako klucz do tabeli.
use std::{collections::HashMap, sync::{atomic::{AtomicUsize, Ordering::Relaxed}, OnceLock}};

include!("i18n_table.rs");

/// (kod w ustawieniach, nazwa we własnym języku); angielski jest główny.
pub const LANGS: [(&str, &str); 5] = [("en", "English"), ("sv", "Svenska"), ("de", "Deutsch"), ("es", "Español"), ("pl", "Polski")];
static LANG: AtomicUsize = AtomicUsize::new(0);

pub fn set(code: &str) {
    LANG.store(LANGS.iter().position(|l| l.0 == code).unwrap_or(0), Relaxed);
}
fn code() -> &'static str {
    LANGS[LANG.load(Relaxed)].0
}

pub fn t(key: &'static str) -> &'static str {
    static MAP: OnceLock<HashMap<&str, &[&str; 4]>> = OnceLock::new();
    let l = LANG.load(Relaxed);
    let found = (l > 0).then(|| MAP.get_or_init(|| TABLE.iter().map(|(k, v)| (*k, v)).collect()).get(key)).flatten();
    found.map_or_else(|| key.split('|').next().unwrap_or(key), |v| v[l - 1])
}

/// Tekst z wartościami w miejscach {0}, {1}...
pub fn tf(key: &'static str, args: &[String]) -> String {
    let text = t(key);
    let mut out = String::with_capacity(text.len() + 32);
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let Some(end) = rest[i..].find('}') else { break };
        out.push_str(rest[i + 1..i + end].parse::<usize>().ok().and_then(|n| args.get(n)).map_or("", |s| s));
        rest = &rest[i + end + 1..];
    }
    out + rest
}

/// Przecinek zamiast kropki tam, gdzie tak się pisze liczby.
pub fn dec(n: String) -> String {
    if code() == "en" { n } else { n.replace('.', ",") }
}

pub fn clips(n: usize) -> String {
    let one = n == 1;
    let w = match code() {
        "sv" => "klipp",
        "de" | "en" | "es" => if one { "clip" } else { "clips" },
        _ => match (n % 10, n % 100) {
            _ if one => "klip",
            (2..=4, h) if !(12..=14).contains(&h) => "klipy",
            _ => "klipów",
        },
    };
    let w = if code() == "de" { w.replace('c', "C") } else { w.into() };
    format!("{n} {w}")
}

/// Dzień i miesiąc, z rokiem tylko gdy jest inny niż bieżący.
pub fn date(day: u16, month: u16, year: Option<u16>) -> String {
    let names = match code() {
        "sv" => "jan feb mars apr maj juni juli aug sep okt nov dec",
        "de" => "Jan. Feb. März Apr. Mai Juni Juli Aug. Sep. Okt. Nov. Dez.",
        "es" => "ene feb mar abr may jun jul ago sep oct nov dic",
        "pl" => "sty lut mar kwi maj cze lip sie wrz paź lis gru",
        _ => "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec",
    };
    let m = names.split(' ').nth(month.clamp(1, 12) as usize - 1).unwrap_or_default();
    let (d, sep) = match code() {
        "en" => (format!("{m} {day}"), ", "),
        "de" => (format!("{day}. {m}"), " "),
        _ => (format!("{day} {m}"), " "),
    };
    year.map_or(d.clone(), |y| format!("{d}{sep}{y}"))
}

/// "5 min temu", a powyżej tygodnia data.
pub fn ago(at: std::time::SystemTime) -> String {
    let s = std::time::SystemTime::now().duration_since(at).map_or(0, |d| d.as_secs());
    let n = |k: &'static str, v: u64| tf(k, &[v.to_string()]);
    match s {
        0..=59 => t("just now").into(),
        ..=3599 => n("{0} min ago", s / 60),
        ..=86_399 => n("{0} h ago", s / 3600),
        ..=172_799 => t("Yesterday").into(),
        ..=604_799 => n("{0} days ago", s / 86_400),
        _ => {
            let (d, now) = (crate::ui::sys::local(at), crate::ui::sys::local(std::time::SystemTime::now()));
            date(d[2], d[1], (d[0] != now[0]).then_some(d[0]))
        }
    }
}

pub fn days(n: u64) -> String {
    if n == 1 { t("1 day").into() } else { tf("{0} days", &[n.to_string()]) }
}

#[cfg(test)]
pub static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    fn sources(dir: &std::path::Path, out: &mut String) {
        for f in std::fs::read_dir(dir).unwrap().flatten() {
            let p = f.path();
            if p.is_dir() {
                sources(&p, out);
            } else if !p.ends_with("i18n.rs") && !p.ends_with("i18n_table.rs") {
                out.push_str(&std::fs::read_to_string(p).unwrap());
            }
        }
    }
    /// Wszystkie klucze użyte w kodzie przez t("...") i tf("...").
    fn used() -> Vec<String> {
        let mut s = String::new();
        sources(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src")), &mut s);
        let mut v = Vec::new();
        for start in ["t(\"", "tf(\""] {
            for (i, _) in s.match_indices(start) {
                if s[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let rest = &s[i + start.len()..];
                let mut end = 0;
                while !rest[end..].starts_with('"') {
                    end += if rest[end..].starts_with('\\') { 2 } else { rest[end..].chars().next().unwrap().len_utf8() };
                }
                v.push(rest[..end].replace("\\\"", "\""));
            }
        }
        v
    }

    #[test]
    fn every_text_has_all_languages() {
        let keys: HashMap<&str, _> = TABLE.iter().map(|(k, v)| (*k, v)).collect();
        assert_eq!(keys.len(), TABLE.len(), "powtórzony klucz");
        let used = used();
        assert!(used.len() > 250, "{}", used.len());
        let missing: Vec<_> = used.iter().filter(|u| !keys.contains_key(u.as_str())).collect();
        assert!(missing.is_empty(), "{missing:#?}");
        fn holes(s: &str) -> Vec<&str> {
            let mut h: Vec<&str> = s.match_indices('{').map(|(i, _)| &s[i..i + 3]).collect();
            h.sort();
            h
        }
        for (k, v) in TABLE {
            for x in v {
                assert!(!x.trim().is_empty() && holes(k) == holes(x), "{k} / {x}");
            }
        }
    }

    #[test]
    fn numbers_dates_and_plurals() {
        let _g = TEST_LOCK.lock().unwrap();
        let all = |f: &dyn Fn() -> String| LANGS.map(|l| { set(l.0); f() });
        assert_eq!(all(&|| clips(1)), ["1 clip", "1 klipp", "1 Clip", "1 clip", "1 klip"]);
        assert_eq!(all(&|| clips(22)), ["22 clips", "22 klipp", "22 Clips", "22 clips", "22 klipy"]);
        assert_eq!(all(&|| date(30, 12, None)), ["Dec 30", "30 dec", "30. Dez.", "30 dic", "30 gru"]);
        assert_eq!(all(&|| dec("1.5".into())), ["1.5", "1,5", "1,5", "1,5", "1,5"]);
        assert_eq!(all(&|| t("Recording|now").into()), ["Recording", "Spelar in", "Nimmt auf", "Grabando", "Nagrywa"]);
        assert_eq!(all(&|| tf("Save {0}", &["1 min".into()])), ["Save 1 min", "Spara 1 min", "1 min speichern", "Guardar 1 min", "Zapisz 1 min"]);
        set("en");
    }
}
