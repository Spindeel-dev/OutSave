//! Automatyczne klipy z Counter-Strike 2. Gra sama wysyła stan rundy (Game State Integration, oficjalna funkcja Valve),
//! gdy w jej folderze leży mały plik z adresem. Nic nie jest wstrzykiwane do gry.
use crate::{fivem::PORT, i18n::{t, tf}};
use anyhow::{Context, Result};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const FILE: &str = "gamestate_integration_outsave.cfg";
/// Plik sprzed zmiany nazwy; z dwoma plikami gra wysyłałaby wszystko podwójnie.
const OLD_FILE: &str = "gamestate_integration_reclip.cfg";
const FOLDER: &str = "steamapps/common/Counter-Strike Global Offensive/game/csgo/cfg";

/// Stan dla okna ustawień.
pub const OFF: u32 = 0;
/// Nie ma CS2 na tym komputerze.
pub const MISSING: u32 = 1;
pub const READY: u32 = 2;
/// Gra już coś przysłała.
pub const HEARD: u32 = 3;

fn file_text(key: &str) -> String {
    format!(
        "\"OutSave\"\n{{\n    \"uri\" \"http://127.0.0.1:{PORT}/cs2\"\n    \"timeout\" \"2.0\"\n    \"buffer\" \"0.1\"\n    \"throttle\" \"0.3\"\n    \"heartbeat\" \"20.0\"\n    \
         \"auth\"\n    {{\n        \"token\" \"{key}\"\n    }}\n    \"data\"\n    {{\n        \"provider\" \"1\"\n        \"map\" \"1\"\n        \"round\" \"1\"\n        \
         \"player_id\" \"1\"\n        \"player_state\" \"1\"\n    }}\n}}\n"
    )
}

/// Wartości spod danej nazwy w pliku Steama: `"path"  "D:\\Gry"`.
fn values<'a>(text: &'a str, name: &'a str) -> impl Iterator<Item = String> + 'a {
    text.lines().filter_map(move |l| {
        let mut p = l.split('"').skip(1).step_by(2);
        (p.next()? == name).then(|| p.next().map(|v| v.replace("\\\\", "\\")))?
    })
}

/// Foldery ustawień CS2 we wszystkich bibliotekach Steama.
fn folders(steam: &Path) -> Vec<PathBuf> {
    let list = std::fs::read_to_string(steam.join("steamapps/libraryfolders.vdf")).unwrap_or_default();
    let mut v = vec![steam.join(FOLDER)];
    v.extend(values(&list, "path").map(|p| Path::new(&p).join(FOLDER)));
    v.retain(|p| p.is_dir());
    v
}

/// Zakłada plik w grze i oddaje hasło z niego; `None`, gdy nie ma CS2.
pub fn install(steam: &Path) -> Result<Option<String>> {
    let mut key = None;
    for d in folders(steam) {
        let old = d.join(OLD_FILE);
        if old.exists() {
            std::fs::remove_file(&old).with_context(|| old.display().to_string())?;
        }
    }
    for p in folders(steam).iter().map(|d| d.join(FILE)) {
        let old = std::fs::read_to_string(&p).unwrap_or_default();
        let k = key.get_or_insert_with(|| values(&old, "token").find(|k| k.len() == 32).unwrap_or_else(new_key)).clone();
        let text = file_text(&k);
        if old != text {
            std::fs::write(&p, text).with_context(|| p.display().to_string())?;
        }
    }
    Ok(key)
}
pub fn uninstall(steam: &Path) {
    for d in folders(steam) {
        for f in [FILE, OLD_FILE] {
            let _ = std::fs::remove_file(d.join(f));
        }
    }
}

fn new_key() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let spot = Box::new(0u8);
    let h = Sha256::digest(format!("{now} {} {:p} {:?}", std::process::id(), spot, std::thread::current().id()));
    h.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// To, co nas obchodzi z danych gry.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Info {
    /// Mecz z rundami, w którym gramy.
    pub playing: bool,
    /// Dane dotyczą nas, a nie oglądanego po śmierci kolegi.
    pub me: bool,
    pub map: String,
    pub round: i64,
    pub over: bool,
    pub alive: bool,
    pub kills: i64,
}

/// `None` = złe hasło albo nie JSON.
pub fn parse(body: &[u8], key: &str) -> Option<Info> {
    let v: Value = serde_json::from_slice(body).ok()?;
    if key.is_empty() || v["auth"]["token"].as_str() != Some(key) {
        return None;
    }
    let p = &v["player"];
    let id = v["provider"]["steamid"].as_str().unwrap_or("");
    let mode = v["map"]["mode"].as_str().unwrap_or("");
    Some(Info {
        // W trybach bez rund licznik zabójstw nie ma końca.
        playing: v["map"].is_object() && !matches!(mode, "" | "deathmatch" | "gungameprogressive" | "training"),
        me: !id.is_empty() && p["steamid"].as_str() == Some(id) && p["state"].is_object(),
        map: v["map"]["name"].as_str().unwrap_or("").rsplit('/').next().unwrap_or("").into(),
        round: v["map"]["round"].as_i64().unwrap_or(0),
        over: v["round"]["phase"] == "over",
        alive: p["state"]["health"].as_i64().unwrap_or(0) > 0,
        kills: p["state"]["round_kills"].as_i64().unwrap_or(0),
    })
}

/// Tyle sekund nagrywamy jeszcze po ostatnim zabójstwie.
const AFTER: i64 = 3;
/// Zapas, żeby pierwsze zabójstwo nie wypadło z bufora.
const BEFORE: i64 = 8;

/// Zbiera zabójstwa z rundy w jeden klip.
#[derive(Default)]
pub struct Watcher {
    map: String,
    kills: i64,
    /// Zabójstwa z tej rundy, które są już w zapisanym klipie.
    saved: i64,
    first: Option<i64>,
    last: i64,
    /// Runda skończona albo zginęliśmy.
    ended: bool,
    /// Gotowe z rundy, która skończyła się, zanim zdążyliśmy zapisać.
    left: Option<String>,
}

impl Watcher {
    fn name(&self) -> String {
        let what = match self.kills {
            1 => t("Kill").to_string(),
            5 => t("Ace").to_string(),
            n => tf("{0} kills", &[n.to_string()]),
        };
        let map = self.map.split_once('_').map_or(self.map.as_str(), |m| m.1);
        let mut c = map.chars();
        match c.next() {
            Some(f) => format!("{what} - {}{}", f.to_uppercase(), c.as_str()),
            None => what,
        }
    }
    fn worth(&self, least: i64) -> bool {
        self.kills > self.saved && self.kills >= least
    }

    pub fn update(&mut self, i: &Info, now: i64, least: i64) {
        // Nowa runda zeruje licznik; śmierć i oglądanie innych go nie ruszają.
        let fresh = !i.playing || i.me && i.kills < self.kills;
        if fresh {
            if self.worth(least) {
                self.left = Some(self.name());
            }
            *self = Watcher { left: self.left.take(), ..Default::default() };
        }
        if !i.playing {
            return;
        }
        self.map.clone_from(&i.map);
        if i.me && i.kills > self.kills {
            self.kills = i.kills;
            self.first.get_or_insert(now);
            self.last = now;
        }
        self.ended = i.over || !i.me || !i.alive;
    }

    /// Nazwa klipu do zapisania teraz. `buffer`: ile sekund wstecz sięga bufor.
    pub fn due(&mut self, now: i64, least: i64, buffer: i64) -> Option<String> {
        if let Some(n) = self.left.take() {
            return Some(n);
        }
        if !self.worth(least) || now - self.last < AFTER {
            return None;
        }
        let old = self.first.is_some_and(|f| now - f >= (buffer - BEFORE).max(AFTER));
        if !self.ended && !old {
            return None;
        }
        let n = self.name();
        self.saved = self.kills;
        self.first = None;
        Some(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(me: bool, kills: i64, health: i64, phase: &str, mode: &str) -> String {
        format!(
            r#"{{"auth":{{"token":"k"}},"provider":{{"steamid":"7"}},"map":{{"mode":"{mode}","name":"de_mirage","phase":"live","round":3}},
            "round":{{"phase":"{phase}"}},"player":{{"steamid":"{}","state":{{"health":{health},"round_kills":{kills}}}}}}}"#,
            if me { 7 } else { 8 }
        )
    }
    fn info(me: bool, kills: i64, health: i64, phase: &str) -> Info {
        parse(json(me, kills, health, phase, "competitive").as_bytes(), "k").unwrap()
    }

    #[test]
    fn reads_state() {
        let i = info(true, 2, 40, "live");
        assert_eq!(i, Info { playing: true, me: true, map: "de_mirage".into(), round: 3, over: false, alive: true, kills: 2 });
        assert!(parse(json(true, 1, 1, "live", "competitive").as_bytes(), "inne").is_none());
        assert!(parse(json(true, 1, 1, "live", "competitive").as_bytes(), "").is_none());
        assert!(parse(b"x", "k").is_none());
        assert!(!parse(json(true, 1, 1, "live", "deathmatch").as_bytes(), "k").unwrap().playing);
        assert!(!parse(br#"{"auth":{"token":"k"},"player":{"activity":"menu"}}"#, "k").unwrap().playing);
    }

    #[test]
    fn one_clip_for_a_round() {
        let mut w = Watcher::default();
        let mut got = vec![];
        // Dwa zabójstwa, śmierć (potem dane kolegi z 4 zabójstwami), koniec rundy, nowa runda.
        for s in 0..60 {
            let i = match s {
                0..=4 => info(true, 0, 100, "live"),
                5..=19 => info(true, 1, 100, "live"),
                20..=29 => info(true, 2, 50, "live"),
                30..=40 => info(false, 4, 100, "live"),
                41..=45 => info(false, 4, 100, "over"),
                _ => info(true, 0, 100, "freezetime"),
            };
            w.update(&i, s, 2);
            got.extend(w.due(s, 2, 60).map(|n| (s, n)));
        }
        assert_eq!(got, [(30, "2 kills - Mirage".to_string())]);
    }

    #[test]
    fn short_buffer_and_limits() {
        // Bufor 30 s nie może czekać do końca rundy; późniejsze zabójstwa robią drugi klip.
        let mut w = Watcher::default();
        let mut got = vec![];
        for s in 0..100 {
            let k = [5, 10, 15, 60, 62].iter().filter(|&&t| s >= t).count() as i64;
            w.update(&info(true, k, 100, if s > 70 { "over" } else { "live" }), s, 3);
            got.extend(w.due(s, 3, 30).map(|n| (s, n)));
        }
        assert_eq!(got, [(27, "3 kills - Mirage".into()), (71, "Ace - Mirage".into())]);
        // Za mało zabójstw: nic.
        let mut w = Watcher::default();
        for s in 0..50 {
            w.update(&info(true, 1, 100, if s > 20 { "over" } else { "live" }), s, 2);
            assert_eq!(w.due(s, 2, 30), None);
        }
        // Wyjście z meczu tuż po zabójstwach.
        let mut w = Watcher::default();
        w.update(&info(true, 3, 100, "live"), 0, 2);
        w.update(&Info::default(), 1, 2);
        assert_eq!((w.due(1, 2, 60).as_deref(), w.due(9, 2, 60)), (Some("3 kills - Mirage"), None));
    }

    #[test]
    fn places_the_file() {
        let d = std::env::temp_dir().join(format!("outsave-steam-{}", std::process::id()));
        let (steam, lib) = (d.join("Steam"), d.join("Gry"));
        std::fs::create_dir_all(steam.join("steamapps")).unwrap();
        assert!(install(&steam).unwrap().is_none());
        std::fs::create_dir_all(lib.join(FOLDER)).unwrap();
        let vdf = format!("\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t\t\"label\"\t\"\"\n\t}}\n}}", lib.display().to_string().replace('\\', "\\\\"));
        std::fs::write(steam.join("steamapps/libraryfolders.vdf"), vdf).unwrap();
        let k = install(&steam).unwrap().unwrap();
        assert!(k.len() == 32 && k != new_key());
        assert_eq!(install(&steam).unwrap().unwrap(), k, "hasło się nie zmienia");
        let f = lib.join(FOLDER).join(FILE);
        assert!(std::fs::read_to_string(&f).unwrap().contains("http://127.0.0.1:47650/cs2"));
        let old = f.with_file_name(OLD_FILE);
        std::fs::write(&old, "x").unwrap();
        install(&steam).unwrap();
        assert!(!old.exists() && f.exists(), "stary plik znika");
        uninstall(&steam);
        assert!(!f.exists());
        std::fs::remove_dir_all(d).unwrap();
        assert_eq!(values("\t\"path\"\t\t\"D:\\\\Gry\\\\Steam\"", "path").next().unwrap(), "D:\\Gry\\Steam");
    }
}
