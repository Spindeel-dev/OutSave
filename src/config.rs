use crate::{codec::Codec, discord, games, i18n::{t, tf}, send};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const VERSION: u32 = 5;
/// Długości do wyboru w oknie programu.
pub const LENGTHS: [(u32, &str); 7] =
    [(15, "15 s"), (30, "30 s"), (60, "1 min"), (120, "2 min"), (300, "5 min"), (600, "10 min"), (1200, "20 min")];

/// Czynności ze skrótem klawiszowym. Numer to też identyfikator w RegisterHotKey (+1).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key {
    Save,
    Start,
    Stop,
    Pause,
    Shot,
    Mic,
    Sound,
    Overlay,
    Library,
}
impl Key {
    pub const ALL: [Key; 9] = [Key::Save, Key::Start, Key::Stop, Key::Pause, Key::Shot, Key::Mic, Key::Sound, Key::Overlay, Key::Library];
    /// Te działają zawsze. Pozostałe tylko w grze i podczas nagrania ekranu,
    /// żeby np. Ctrl+B nie przestało pogrubiać tekstu w innych programach.
    pub fn everywhere(self) -> bool {
        matches!(self, Key::Save | Key::Start)
    }
}

/// Kiedy usuwać najstarsze klipy.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Clean {
    Limit,
    Dysk,
    Wiek,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Corner {
    LewyGorny,
    PrawyGorny,
    LewyDolny,
    PrawyDolny,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    Niska,
    Srednia,
    Wysoka,
    Najwyzsza,
}
impl Quality {
    pub const ALL: [(Quality, &'static str); 4] = [
        (Quality::Niska, "Low"),
        (Quality::Srednia, "Medium"),
        (Quality::Wysoka, "High"),
        (Quality::Najwyzsza, "Highest"),
    ];
    /// Mb/s dla 1080p60.
    fn base(self) -> f64 {
        match self {
            Quality::Niska => 6.0,
            Quality::Srednia => 10.0,
            Quality::Wysoka => 16.0,
            Quality::Najwyzsza => 30.0,
        }
    }
}

/// Ustawienia jednej gry; `None` = jak w ogólnych.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default)]
#[serde(default, deny_unknown_fields)]
pub struct ForGame {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sekundy: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_wysokosc: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fps: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bitrate_mbps: Option<u32>,
}

/// Kanał Discorda, na który można wysłać klip.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Channel {
    pub nazwa: String,
    /// "numer/klucz" webhooka. Kto go zna, może pisać na kanale, więc nie trafia do dziennika.
    pub adres: String,
    /// Największy plik, MB.
    #[serde(default = "small")]
    pub limit: u32,
}
fn small() -> u32 {
    send::LIMITS[0]
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub wersja: u32,
    pub sekundy: u32,
    pub jakosc: Quality,
    /// 0 = bez zmniejszania.
    pub max_wysokosc: u32,
    pub fps: u32,
    /// 0 = według `jakosc`.
    pub bitrate_mbps: u32,
    pub kursor: bool,
    /// Nagrywaj zawsze, także pulpit.
    pub zawsze: bool,
    /// Identyfikatory z `games::GAMES`.
    pub gry: Vec<String>,
    /// Początki nazw plików .exe dodanych przez użytkownika.
    pub inne_gry: Vec<String>,
    pub monitor: u32,
    pub mikrofon: bool,
    pub glosnosc_mikrofonu: f32,
    pub osobne_sciezki: bool,
    pub dzwiek_po_zapisie: bool,
    pub skrot: String,
    pub folder: String,
    /// Kod z `i18n::LANGS`.
    pub jezyk: String,
    pub akcent: String,
    /// Wielkość okna w procentach.
    pub skala: u32,
    /// "ciemny" albo "czarny".
    pub motyw: String,

    /// Bufor powtórek. Wyłączony: tylko nagrania ekranu na żądanie.
    pub bufor: bool,
    pub kodek: Codec,
    /// Nazwa kodera; pusta = najlepszy na karcie, "cpu" = procesor.
    pub koder: String,
    /// Identyfikatory urządzeń; puste = domyślne w Windows.
    pub wyjscie: String,
    pub wejscie: String,
    pub dzwiek_systemu: bool,
    pub glosnosc_systemu: f32,
    pub tylko_gra: bool,
    pub redukcja_szumow: bool,
    pub discord: bool,
    pub glosnosc_discorda: f32,
    pub discord_osobno: bool,

    pub skrot_start: String,
    pub skrot_stop: String,
    pub skrot_pauza: String,
    pub skrot_zrzut: String,
    pub skrot_mikrofon: String,
    pub skrot_dzwiek: String,
    pub skrot_nakladka: String,
    pub skrot_biblioteka: String,

    pub nakladka: bool,
    pub pozycja_nakladki: Corner,
    pub licznik_fps: bool,
    pub powiadomienie_klip: bool,
    pub powiadomienie_dysk: bool,
    /// Autostart bez okna.
    pub start_w_tle: bool,
    /// Zamknięcie okna zostawia nagrywarkę przy zegarze.
    pub do_zasobnika: bool,

    /// Status na profilu Discorda; `discord_id` tylko bez wbudowanego numeru aplikacji.
    pub profil_discord: bool,
    pub profil_gra: bool,
    pub profil_link: bool,
    pub discord_id: String,

    /// Serwer FiveM może poprosić o zapis klipu.
    pub fivem: bool,
    /// Klipy z rund w CS2, od tylu zabójstw.
    pub cs2: bool,
    pub cs2_od: u32,

    /// Sprawdzanie GitHuba i instalowanie nowych wersji bez pytania.
    pub aktualizacje: bool,

    pub grupuj: bool,
    pub czyszczenie: bool,
    pub kiedy_czyscic: Clean,
    pub chron_ulubione: bool,
    pub limit_gb: u32,

    // Tabele muszą być na końcu pliku.
    pub kanaly: Vec<Channel>,
    /// Klucz jak w `find_game`.
    pub osobne: BTreeMap<String, ForGame>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            wersja: VERSION,
            sekundy: 60,
            jakosc: Quality::Wysoka,
            max_wysokosc: 1080,
            fps: 60,
            bitrate_mbps: 0,
            kursor: true,
            zawsze: false,
            gry: games::GAMES.iter().map(|g| g.id.to_string()).collect(),
            inne_gry: vec![],
            monitor: 0,
            mikrofon: true,
            glosnosc_mikrofonu: 1.0,
            osobne_sciezki: true,
            dzwiek_po_zapisie: true,
            skrot: "F8".into(),
            folder: String::new(),
            jezyk: "en".into(),
            akcent: "mietowy".into(),
            skala: 100,
            motyw: "ciemny".into(),
            bufor: true,
            kodek: Codec::H264,
            koder: String::new(),
            wyjscie: String::new(),
            wejscie: String::new(),
            dzwiek_systemu: true,
            glosnosc_systemu: 1.0,
            tylko_gra: false,
            redukcja_szumow: false,
            discord: false,
            glosnosc_discorda: 1.0,
            discord_osobno: true,
            skrot_start: "F9".into(),
            skrot_stop: "F10".into(),
            skrot_pauza: "F7".into(),
            skrot_zrzut: "Ctrl+F12".into(),
            skrot_mikrofon: "Ctrl+M".into(),
            skrot_dzwiek: "Ctrl+G".into(),
            skrot_nakladka: "Ctrl+F11".into(),
            skrot_biblioteka: "Ctrl+B".into(),
            nakladka: true,
            pozycja_nakladki: Corner::PrawyGorny,
            licznik_fps: false,
            powiadomienie_klip: true,
            powiadomienie_dysk: true,
            start_w_tle: true,
            do_zasobnika: true,
            // Dane o grze trafiają na Discorda dopiero za zgodą użytkownika.
            profil_discord: false,
            profil_gra: true,
            profil_link: true,
            discord_id: String::new(),
            fivem: false,
            cs2: false,
            cs2_od: 2,
            aktualizacje: true,
            grupuj: true,
            // Kasowanie plików włącza dopiero użytkownik.
            czyszczenie: false,
            kiedy_czyscic: Clean::Limit,
            chron_ulubione: true,
            limit_gb: 100,
            kanaly: vec![],
            osobne: BTreeMap::new(),
        }
    }
}

/// Własny skrót zapisu ma pierwszeństwo przed nowymi skrótami domyślnymi.
fn free_keys(t: &mut toml::Table, key: &str) {
    let d = Config::default();
    for k in Key::ALL.into_iter().skip(1).filter(|k| same_key(d.key(*k), key)) {
        t.insert(k.field().into(), "".into());
    }
}
fn same_key(a: &str, b: &str) -> bool {
    parse_hotkey(a).ok().is_some_and(|a| parse_hotkey(b).ok() == Some(a))
}

/// Wersja 1 miała jedną listę początków nazw .exe, a pusta znaczyła "nagrywaj wszystko".
fn migrate(t: &mut toml::Table) {
    if let Some(v) = t.insert("wersja".into(), (VERSION as i64).into()) {
        // Wersja 2 miała niebieski jako domyślny; teraz domyślny jest kolor logo.
        if v.as_integer() == Some(2) && t.get("akcent").and_then(|a| a.as_str()) == Some("niebieski") {
            t.remove("akcent");
        }
        // Do wersji 3 zapis klipu był domyślnie pod F9, teraz F9 zaczyna nagranie ekranu.
        let key = t.get("skrot").and_then(|a| a.as_str()).unwrap_or("F9").to_string();
        if v.as_integer() < Some(4) {
            if key == "F9" {
                t.remove("skrot");
            } else {
                free_keys(t, &key);
            }
        }
        // Do wersji 4 domyślne były F12 (zastrzeżony przez Windows) i Alt+Z (nakładka NVIDIA).
        if v.as_integer() < Some(5) {
            for (field, old) in [("skrot_zrzut", "F12"), ("skrot_nakladka", "Alt+Z")] {
                if t.get(field).and_then(|a| a.as_str()).is_some_and(|k| k.eq_ignore_ascii_case(old)) {
                    t.remove(field);
                    let new = Config::default().key(Key::ALL.into_iter().find(|k| k.field() == field).unwrap()).to_string();
                    let taken = Key::ALL.into_iter().any(|k| t.get(k.field()).and_then(|a| a.as_str()).is_some_and(|x| same_key(x, &new)));
                    if taken {
                        t.insert(field.into(), "".into());
                    }
                }
            }
        }
        return;
    }
    if let Some(k) = t.get("skrot").and_then(|a| a.as_str()).map(String::from) {
        free_keys(t, &k);
    }
    let Some(toml::Value::Array(old)) = t.remove("gry") else { return };
    if old.is_empty() {
        t.insert("zawsze".into(), true.into());
    }
    let own: Vec<toml::Value> = old
        .into_iter()
        .filter(|v| v.as_str().is_some_and(|s| !s.trim().is_empty() && games::identify(s, "", "").is_none()))
        .collect();
    t.insert("inne_gry".into(), own.into());
}

impl Key {
    fn field(self) -> &'static str {
        match self {
            Key::Save => "skrot",
            Key::Start => "skrot_start",
            Key::Stop => "skrot_stop",
            Key::Pause => "skrot_pauza",
            Key::Shot => "skrot_zrzut",
            Key::Mic => "skrot_mikrofon",
            Key::Sound => "skrot_dzwiek",
            Key::Overlay => "skrot_nakladka",
            Key::Library => "skrot_biblioteka",
        }
    }
}

impl Config {
    pub fn key(&self, k: Key) -> &str {
        match k {
            Key::Save => &self.skrot,
            Key::Start => &self.skrot_start,
            Key::Stop => &self.skrot_stop,
            Key::Pause => &self.skrot_pauza,
            Key::Shot => &self.skrot_zrzut,
            Key::Mic => &self.skrot_mikrofon,
            Key::Sound => &self.skrot_dzwiek,
            Key::Overlay => &self.skrot_nakladka,
            Key::Library => &self.skrot_biblioteka,
        }
    }
    pub fn key_mut(&mut self, k: Key) -> &mut String {
        match k {
            Key::Save => &mut self.skrot,
            Key::Start => &mut self.skrot_start,
            Key::Stop => &mut self.skrot_stop,
            Key::Pause => &mut self.skrot_pauza,
            Key::Shot => &mut self.skrot_zrzut,
            Key::Mic => &mut self.skrot_mikrofon,
            Key::Sound => &mut self.skrot_dzwiek,
            Key::Overlay => &mut self.skrot_nakladka,
            Key::Library => &mut self.skrot_biblioteka,
        }
    }
    /// Czynność, która już używa tego skrótu.
    pub fn key_taken(&self, by: Key, key: &str) -> Option<Key> {
        Key::ALL.into_iter().find(|k| *k != by && same_key(self.key(*k), key))
    }

    /// Numer aplikacji Discorda, jeśli status ma być pokazywany; inaczej pusty.
    pub fn discord_app(&self) -> &str {
        let id = if discord::APP_ID.is_empty() { self.discord_id.trim() } else { discord::APP_ID };
        if self.profil_discord && discord::valid_id(id) { id } else { "" }
    }

    /// Ścieżki dźwięku w pliku. Źródło bez osobnej ścieżki trafia do "Game", więc suma
    /// ścieżek poza "Mix" to zawsze cały dźwięk.
    pub fn tracks(&self) -> Vec<&'static str> {
        let (mic, discord) = (self.mikrofon && self.osobne_sciezki, self.discord && self.discord_osobno);
        let mut v = Vec::new();
        if mic || discord {
            v.extend(["Mix", "Game"]);
            v.extend(mic.then_some("Microphone"));
            v.extend(discord.then_some("Discord"));
        } else {
            v.push(if self.mikrofon || self.discord { "Mix" } else { "Game" });
        }
        v
    }

    pub fn parse(text: &str) -> Result<Config> {
        let mut t: toml::Table = text.trim_start_matches('\u{feff}').parse()?;
        migrate(&mut t);
        let c: Config = t.try_into()?;
        c.check()?;
        for g in c.osobne.keys() {
            c.for_game(g).check().with_context(|| g.clone())?;
        }
        if c.kanaly.iter().any(|k| send::parse(&k.adres).as_deref() != Some(&k.adres) || !(1..=500).contains(&k.limit)) {
            bail!("kanaly: wrong webhook address or limit");
        }
        Ok(c)
    }

    fn check(&self) -> Result<()> {
        let c = self;
        if !(5..=1200).contains(&c.sekundy) {
            bail!("sekundy: allowed 5-1200, found {}", c.sekundy);
        }
        if !(10..=240).contains(&c.fps) {
            bail!("fps: allowed 10-240, found {}", c.fps);
        }
        if c.max_wysokosc != 0 && c.max_wysokosc < 240 {
            bail!("max_wysokosc: 0 or at least 240");
        }
        if c.bitrate_mbps > 150 {
            bail!("bitrate_mbps: at most 150");
        }
        for (n, v) in [("mikrofonu", c.glosnosc_mikrofonu), ("systemu", c.glosnosc_systemu), ("discorda", c.glosnosc_discorda)] {
            if !(0.0..=4.0).contains(&v) {
                bail!("glosnosc_{n}: allowed 0.0-4.0");
            }
        }
        if !(1..=5).contains(&c.cs2_od) {
            bail!("cs2_od: allowed 1-5");
        }
        if !(1..=100_000).contains(&c.limit_gb) {
            bail!("limit_gb: allowed 1-100000");
        }
        if !(80..=130).contains(&c.skala) {
            bail!("skala: allowed 80-130");
        }
        for k in Key::ALL.into_iter().filter(|k| *k == Key::Save || !c.key(*k).is_empty()) {
            parse_hotkey(c.key(k))?;
        }
        Ok(())
    }

    /// Ustawienia, z którymi nagrywamy daną grę.
    pub fn for_game(&self, key: &str) -> Config {
        let mut c = self.clone();
        if let Some(g) = self.osobne.get(key) {
            c.sekundy = g.sekundy.unwrap_or(c.sekundy);
            c.fps = g.fps.unwrap_or(c.fps);
            c.max_wysokosc = g.max_wysokosc.unwrap_or(c.max_wysokosc);
            c.bitrate_mbps = g.bitrate_mbps.unwrap_or(c.bitrate_mbps);
        }
        c
    }

    pub fn load(path: &std::path::Path) -> Result<Config> {
        if !path.exists() {
            let c = Config::default();
            c.save(path)?;
            return Ok(c);
        }
        let text = std::fs::read_to_string(path)?;
        Config::parse(&text).with_context(|| format!("error in {}", path.display()))
    }

    pub fn save(&self, path: &std::path::Path) -> Result<()> {
        let text = format!("# OutSave settings. Easiest to change in the app window.\n{}", toml::to_string(self)?);
        std::fs::create_dir_all(path.parent().context("settings folder")?)?;
        let tmp = path.with_extension("nowy");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    /// Bitrate w b/s. Rośnie wolniej niż liczba pikseli, bo większy obraz lepiej się kompresuje.
    pub fn bitrate(&self, w: u32, h: u32) -> u32 {
        if self.bitrate_mbps > 0 {
            return self.bitrate_mbps * 1_000_000;
        }
        let ratio = (w as f64 * h as f64 * self.fps as f64) / (1920.0 * 1080.0 * 60.0);
        ((self.jakosc.base() * ratio.powf(0.75)).clamp(2.0, 120.0) * 1e6) as u32
    }

    /// Największy rozmiar pełnego klipu w bajtach (obraz + dźwięk).
    pub fn clip_bytes(&self, w: u32, h: u32) -> u64 {
        let tracks = self.tracks().len() as u64;
        self.sekundy as u64 * (self.bitrate(w, h) as u64 / 8 + tracks * 24_000)
    }

    pub fn length_text(&self) -> String {
        length_text(self.sekundy)
    }

    /// Czy zmiana wymaga ponownego uruchomienia nagrywania (i wyczyszczenia bufora).
    pub fn needs_restart(&self, new: &Config) -> bool {
        // Zostaje to, co widzi silnik; reszta działa bez przerywania bufora.
        let key = |c: &Config| Config {
            zawsze: c.zawsze,
            bufor: c.bufor,
            monitor: c.monitor,
            jakosc: c.jakosc,
            max_wysokosc: c.max_wysokosc,
            fps: c.fps,
            bitrate_mbps: c.bitrate_mbps,
            kursor: c.kursor,
            kodek: c.kodek,
            koder: c.koder.clone(),
            wyjscie: c.wyjscie.clone(),
            wejscie: c.wejscie.clone(),
            dzwiek_systemu: c.dzwiek_systemu,
            glosnosc_systemu: c.glosnosc_systemu,
            tylko_gra: c.tylko_gra,
            mikrofon: c.mikrofon,
            glosnosc_mikrofonu: c.glosnosc_mikrofonu,
            osobne_sciezki: c.osobne_sciezki,
            redukcja_szumow: c.redukcja_szumow,
            discord: c.discord,
            glosnosc_discorda: c.glosnosc_discorda,
            discord_osobno: c.discord_osobno,
            ..Default::default()
        };
        key(self) != key(new)
    }

    /// (klucz ustawień, nazwa), jeśli okno należy do gry włączonej w ustawieniach.
    pub fn find_game(&self, exe: &str, class: &str, title: &str) -> Option<(String, String)> {
        if let Some(g) = games::identify(exe, class, title).filter(|g| self.gry.iter().any(|x| x == g.id)) {
            return Some((g.id.into(), g.name.into()));
        }
        let low = exe.to_lowercase();
        self.inne_gry
            .iter()
            .map(|g| g.trim().to_lowercase())
            .find(|g| !g.is_empty() && low.starts_with(g))
            .map(|g| (g, safe_name(exe.strip_suffix(".exe").unwrap_or(exe))))
    }
}

pub fn length_text(s: u32) -> String {
    LENGTHS.iter().find(|l| l.0 == s).map_or(format!("{s} s"), |l| l.1.into())
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Hotkey {
    /// Bity jak w RegisterHotKey: Alt 1, Ctrl 2, Shift 4, Win 8.
    pub mods: u32,
    pub vk: u32,
}

pub fn parse_hotkey(s: &str) -> Result<Hotkey> {
    let mut mods = 0;
    let mut vk = None;
    for part in s.split('+').map(|p| p.trim().to_uppercase()) {
        match part.as_str() {
            "ALT" => mods |= 1,
            "CTRL" | "CONTROL" => mods |= 2,
            "SHIFT" => mods |= 4,
            "WIN" => mods |= 8,
            k => {
                let code = key_code(k).with_context(|| tf("unknown key \"{0}\" in the shortcut \"{1}\"", &[k.into(), s.into()]))?;
                if vk.replace(code).is_some() {
                    bail!("the shortcut \"{s}\" has more than one regular key");
                }
            }
        }
    }
    let vk = vk.with_context(|| format!("the shortcut \"{s}\" has no key"))?;
    if mods & !4 == 0 && vk < 0x60 && (0x30..=0x5A).contains(&vk) {
        bail!("{}", tf("the shortcut \"{0}\" would block normal typing, add Ctrl or Alt", &[s.into()]));
    }
    if vk == 0x7B && mods & !4 == 0 {
        bail!("{}", t("Windows keeps F12 for itself, add Ctrl or Alt"));
    }
    Ok(Hotkey { mods, vk })
}

fn key_code(k: &str) -> Option<u32> {
    let b = k.as_bytes();
    if let [c @ (b'A'..=b'Z' | b'0'..=b'9')] = b {
        return Some(*c as u32);
    }
    if let Some(n) = k.strip_prefix("NUM").and_then(|n| n.parse::<u32>().ok()) {
        return (n <= 9).then_some(0x60 + n);
    }
    if let Some(n) = k.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
        return (1..=24).contains(&n).then_some(0x6F + n);
    }
    Some(match k {
        "INSERT" | "INS" => 0x2D,
        "DELETE" | "DEL" => 0x2E,
        "HOME" => 0x24,
        "END" => 0x23,
        "PAGEUP" | "PGUP" => 0x21,
        "PAGEDOWN" | "PGDN" => 0x22,
        "PAUSE" => 0x13,
        "SCROLLLOCK" => 0x91,
        "PRINTSCREEN" => 0x2C,
        _ => return None,
    })
}

/// Rozmiar nagrania: parzysty, nie wyższy niż limit, z zachowaniem proporcji.
pub fn output_size(w: u32, h: u32, max_h: u32) -> (u32, u32) {
    if max_h == 0 || h <= max_h {
        return (w & !1, h & !1);
    }
    let nw = (w as u64 * max_h as u64 + h as u64 / 2) / h as u64;
    ((nw as u32 + 1) & !1, max_h & !1)
}

/// Nazwa bez znaków zakazanych w Windows.
pub fn safe_name(s: &str) -> String {
    let t: String = s.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    let t = t.trim_matches([' ', '.']).to_string();
    if t.is_empty() { "Clip".into() } else { t }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_and_load() {
        let c = Config { sekundy: 1200, jakosc: Quality::Najwyzsza, folder: "D:\\Klipy 'x'".into(), ..Default::default() };
        let p = std::env::temp_dir().join(format!("outsave-cfg-{}", std::process::id())).join("config.toml");
        c.save(&p).unwrap();
        assert_eq!(Config::load(&p).unwrap(), c);
        std::fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }

    #[test]
    fn migrates_first_version() {
        let c = Config::parse("\u{feff}sekundy = 90\ngry = [\"FiveM\", \"GTA5\", \"eldenring\"]\nmikrofon = false").unwrap();
        assert_eq!((c.sekundy, c.mikrofon, c.zawsze), (90, false, false));
        assert_eq!(c.inne_gry, ["eldenring"]);
        assert_eq!(c.gry, Config::default().gry);
        assert!(Config::parse("gry = []").unwrap().zawsze);
        assert!(Config::parse("wersja = 2\ngry = []").unwrap().gry.is_empty());
        let accent = |s: &str| Config::parse(s).unwrap().akcent;
        assert_eq!(accent("wersja = 2\nakcent = \"niebieski\""), "mietowy");
        assert_eq!(accent("wersja = 3\nakcent = \"niebieski\""), "niebieski");
        assert_eq!(accent("wersja = 2\nakcent = \"fioletowy\""), "fioletowy");
        let keys = |s: &str| { let c = Config::parse(s).unwrap(); (c.skrot, c.skrot_start, c.skrot_stop) };
        let k = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
        assert_eq!(keys("wersja = 3\nskrot = \"F9\""), k("F8", "F9", "F10"));
        assert_eq!(keys("wersja = 3\nskrot = \"F10\""), k("F10", "F9", ""));
        assert_eq!(keys("skrot = \"f9\""), k("f9", "", "F10"));
        let new = |s: &str| { let c = Config::parse(s).unwrap(); (c.skrot_zrzut, c.skrot_nakladka) };
        assert_eq!(new("wersja = 4\nskrot_zrzut = \"F12\"\nskrot_nakladka = \"Alt+Z\""), ("Ctrl+F12".into(), "Ctrl+F11".into()));
        assert_eq!(new("wersja = 4\nskrot = \"Ctrl+F12\"\nskrot_zrzut = \"F12\"\nskrot_nakladka = \"Alt+X\""), ("".into(), "Alt+X".into()));
        assert!(parse_hotkey("F12").is_err() && parse_hotkey("Shift+F12").is_err() && parse_hotkey("Alt+F12").is_ok());
        assert_eq!(keys("wersja = 4\nskrot = \"F9\"\nskrot_start = \"\""), k("F9", "", "F10"));
    }

    #[test]
    fn audio_tracks() {
        let c = |mic, own, discord, own_d| Config { mikrofon: mic, osobne_sciezki: own, discord, discord_osobno: own_d, ..Default::default() }.tracks();
        assert_eq!(c(true, true, false, true), ["Mix", "Game", "Microphone"]);
        assert_eq!(c(true, true, true, true), ["Mix", "Game", "Microphone", "Discord"]);
        assert_eq!(c(true, false, true, true), ["Mix", "Game", "Discord"]);
        assert_eq!(c(true, false, true, false), ["Mix"]);
        assert_eq!(c(false, true, false, true), ["Game"]);
        assert_eq!(Config::default().key_taken(Key::Stop, "f9"), Some(Key::Start));
    }

    #[test]
    fn games_with_own_settings() {
        let mut c = Config { fps: 60, sekundy: 60, ..Default::default() };
        c.osobne.insert("cs2".into(), ForGame { sekundy: Some(30), fps: Some(120), ..Default::default() });
        c.kanaly.push(Channel { nazwa: "klipy \"x\"".into(), adres: "12345678901234567/a-B_c".into(), limit: 10 });
        let text = toml::to_string(&c).unwrap();
        assert_eq!(Config::parse(&text).unwrap(), c, "{text}");
        let g = c.for_game("cs2");
        assert_eq!((g.sekundy, g.fps, g.max_wysokosc), (30, 120, c.max_wysokosc));
        assert!(c.needs_restart(&g) && c.for_game("roblox") == c);
        c.osobne.insert("roblox".into(), ForGame { sekundy: Some(120), ..Default::default() });
        assert!(!c.needs_restart(&c.for_game("roblox")), "sama długość nie przerywa bufora");
        assert!(Config::parse("wersja = 5\n[osobne.cs2]\nfps = 1000").is_err());
        assert!(Config::parse("wersja = 5\n[[kanaly]]\nnazwa = \"a\"\nadres = \"https://zle.pl/1/a\"").is_err());
    }

    #[test]
    fn rejects_bad_values() {
        assert!(Config::parse("sekundy = 0").is_err());
        assert!(Config::parse("sekuny = 30").is_err());
        assert!(Config::parse("skrot = \"Q\"").is_err());
        assert_eq!(Config::parse("sekundy = 30").unwrap().fps, 60);
    }

    #[test]
    fn hotkeys() {
        assert_eq!(parse_hotkey("F9").unwrap(), Hotkey { mods: 0, vk: 0x78 });
        assert_eq!(parse_hotkey("ctrl + Shift+k").unwrap(), Hotkey { mods: 6, vk: 0x4B });
        assert!(parse_hotkey("Ctrl").is_err());
        assert!(parse_hotkey("F9+F10").is_err());
        assert!(parse_hotkey("").is_err());
    }

    #[test]
    fn sizes_and_games() {
        assert_eq!(output_size(2560, 1440, 1080), (1920, 1080));
        assert_eq!(output_size(3440, 1440, 1080), (2580, 1080));
        assert_eq!(output_size(1366, 768, 1080), (1366, 768));
        let c = Config::default();
        assert_eq!(c.find_game("FiveM_b3258_GTAProcess.exe", "", ""), Some(("fivem".into(), "FiveM".into())));
        assert_eq!(c.find_game("chrome.exe", "", ""), None);
        let own = Config { gry: vec![], inne_gry: vec!["eldenring".into()], ..c.clone() };
        assert_eq!(own.find_game("cs2.exe", "", ""), None);
        assert_eq!(own.find_game("EldenRing.exe", "", ""), Some(("eldenring".into(), "EldenRing".into())));
        assert!(!c.needs_restart(&Config { sekundy: 5, ..c.clone() }));
        assert!(c.needs_restart(&Config { fps: 30, ..c.clone() }));
        assert_eq!(c.bitrate(1920, 1080), 16_000_000);
    }
}
