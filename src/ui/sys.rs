//! Połączenie okna z systemem i z nagrywarką. Poza Windows: atrapy do podglądu wyglądu.
use super::State;

pub const TITLE: &str = "OutSave";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Save = 1,
    Pause = 2,
    Reload = 3,
    HotkeyOff = 4,
    HotkeyOn = 5,
    Quit = 6,
    RecordStart = 7,
    RecordStop = 8,
    RecordPause = 9,
    Mic = 10,
    Sound = 11,
    Shot = 12,
    Show = 13,
    /// Instaluje pobraną wersję i otwiera ją z oknem.
    Update = 14,
    CheckUpdate = 15,
}

/// Nagrywarka trzyma stan w tytule swojego ukrytego okna: "litera|opis".
pub fn parse_state(s: &str) -> (State, String) {
    let (k, text) = s.split_once('|').unwrap_or(("", s));
    let st = match k {
        "N" => State::Recording,
        "C" => State::Waiting,
        "W" => State::Paused,
        "Z" => State::Saving,
        "B" => State::Error,
        "D" => State::Disabled,
        _ => State::Off,
    };
    (st, text.to_string())
}

#[cfg(windows)]
pub use crate::win::{audio::MicTest, player::{filmstrip, Player}, shell::*, sound::peaks};

#[cfg(not(windows))]
mod fake {
    use super::*;
    use crate::{config::Config, edit::Loaded, export::Plan, telemetry::Telemetry};
    use eframe::egui::ColorImage;
    use std::{path::{Path, PathBuf}, sync::{atomic::Ordering::Relaxed, Arc, Mutex, OnceLock}, time::{Duration, Instant}};

    fn root() -> PathBuf {
        std::env::var_os("OUTSAVE_DEMO").map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
    }
    fn clock() -> f64 {
        static T: OnceLock<Instant> = OnceLock::new();
        T.get_or_init(Instant::now).elapsed().as_secs_f64()
    }
    pub fn config_path() -> PathBuf {
        root().join("config.toml")
    }
    pub fn clips_folder(_: &Config) -> PathBuf {
        root().join("klipy")
    }
    pub fn state() -> (State, String) {
        parse_state(&std::env::var("OUTSAVE_STATE").unwrap_or("N|Counter-Strike 2".into()))
    }
    pub fn telemetry() -> Option<&'static Telemetry> {
        static T: OnceLock<Telemetry> = OnceLock::new();
        let t = T.get_or_init(Telemetry::default);
        let c = clock();
        t.frames.store((c * 60.0) as u64, Relaxed);
        t.encoded.store((c * 60.0) as u64, Relaxed);
        t.video_bytes.store((c * 1.9e6 + (c * 1.3).sin() * 5e5 + 1e6) as u64, Relaxed);
        t.ram.store(94_000_000, Relaxed);
        t.buffer_ms.store(27_000, Relaxed);
        t.width.store(1920, Relaxed);
        t.height.store(1080, Relaxed);
        t.hardware.store(1, Relaxed);
        t.cpu.store(13, Relaxed);
        t.mic_open.store(1, Relaxed);
        if let Some(s) = std::env::var("OUTSAVE_UPDATE").ok().and_then(|s| s.parse().ok()) {
            t.update.store(s, Relaxed);
            t.update_version.store(crate::update::Version(0, 8, 0).pack(), Relaxed);
        }
        t.discord.store(crate::discord::CONNECTED, Relaxed);
        t.fivem.store(crate::fivem::READY, Relaxed);
        t.cs2.store(crate::cs2::READY, Relaxed);
        t.peak_game.store(9000 + ((c * 9.0).sin() * 5000.0) as u32, Relaxed);
        t.peak_mic.store(4500 + ((c * 7.0).sin() * 2000.0) as u32, Relaxed);
        t.set_gpu("NVIDIA GeForce RTX 4060");
        if std::env::var_os("OUTSAVE_REC").is_some() {
            t.rec.store(1, Relaxed);
            t.rec_seconds.store(151 + c as u32, Relaxed);
        }
        Some(t)
    }
    /// Obraz obok klipu: "<czas modyfikacji pliku>.rgb" nie zależy od nazwy po przeniesieniu do kosza.
    pub fn thumbnail(p: &Path) -> Option<ColorImage> {
        let n = std::fs::metadata(p).ok()?.len();
        let b = std::fs::read(root().join("obrazy").join(format!("{n}.rgb"))).ok()?;
        (b.len() == 480 * 270 * 3).then(|| ColorImage::from_rgb([480, 270], &b))
    }
    pub fn game_icon(_: &str) -> Option<ColorImage> {
        None
    }
    pub fn filmstrip(p: &Path, _: f64, n: usize, mut each: impl FnMut(usize, ColorImage) -> bool) {
        for i in 0..n {
            if !thumbnail(p).is_some_and(|t| each(i, t)) {
                return;
            }
        }
    }
    pub fn peaks(_: Arc<Loaded>, tracks: &[usize], n: usize, mut each: impl FnMut(usize, usize, f32) -> bool) {
        for k in 0..tracks.len() {
            for i in 0..n {
                let x = i as f32 / n as f32;
                let slow = ((x * 23.0 + k as f32).sin() * (x * 7.0).cos()).abs();
                let v = (slow * 0.35 + 0.03) * (0.4 + 0.6 * ((i * 7919 + k * 31) % 97) as f32 / 97.0);
                if !each(k, i, v) {
                    return;
                }
            }
        }
    }
    /// Udaje postęp, a na końcu kopiuje źródło.
    pub fn export(l: Arc<Loaded>, plan: &Plan, to: &Path, progress: &(dyn Fn(f32) -> bool + Sync)) -> Result<(), String> {
        for i in 0..30 {
            std::thread::sleep(Duration::from_millis(100));
            if !progress(i as f32 / 30.0) {
                return Err("export cancelled".into());
            }
        }
        let c = l.cut(plan.parts[0].0, plan.parts[0].1, &[0]).map_err(|e| e.to_string())?;
        crate::edit::save(&c, &["Mix"], to).map(drop).map_err(|e| format!("{e:#}"))
    }
    pub struct Player {
        frame: Option<ColorImage>,
        at: f64,
        since: Option<f64>,
        speed: f64,
    }
    impl Player {
        pub fn open(l: Arc<Loaded>, _: Vec<usize>, _: impl Fn() + Send + 'static) -> Result<Player, String> {
            let n: u64 = Loaded::bytes(&l.clip);
            let dir = root().join("obrazy");
            // Najbliższy rozmiarem pliku obraz to obraz tego klipu.
            let best = std::fs::read_dir(dir).into_iter().flatten().flatten()
                .filter_map(|f| Some((f.path().file_stem()?.to_string_lossy().parse::<u64>().ok()?.checked_sub(n)?, f.path())))
                .min_by_key(|x| x.0);
            let frame = best.and_then(|b| std::fs::read(b.1).ok()).map(|b| ColorImage::from_rgb([480, 270], &b));
            Ok(Player { frame, at: 0.0, since: None, speed: 1.0 })
        }
        pub fn frame(&mut self) -> Option<ColorImage> {
            self.frame.take()
        }
        pub fn play(&mut self) {
            self.since = Some(clock());
        }
        pub fn pause(&mut self) {
            self.at = self.time();
            self.since = None;
        }
        pub fn seek(&mut self, t: f64) {
            self.at = t;
            self.since = self.since.map(|_| clock());
        }
        pub fn time(&self) -> f64 {
            self.at + self.since.map_or(0.0, |s| (clock() - s) * self.speed)
        }
        pub fn speed(&mut self, v: f64) {
            self.at = self.time();
            self.since = self.since.map(|_| clock());
            self.speed = v;
        }
        pub fn volume(&mut self, _: f32) {}
        pub fn gains(&mut self, _: &[f32]) {}
        pub fn error(&self) -> Option<String> {
            None
        }
    }
    pub struct MicTest {
        pub levels: Arc<Mutex<Vec<f32>>>,
        pub state: Arc<Mutex<Result<bool, String>>>,
    }
    impl MicTest {
        pub fn start(_: &Config) -> MicTest {
            let t = MicTest { levels: Default::default(), state: Arc::new(Mutex::new(Ok(true))) };
            let (l, s) = (t.levels.clone(), t.state.clone());
            std::thread::spawn(move || {
                for i in 0..150 {
                    std::thread::sleep(Duration::from_millis(33));
                    l.lock().unwrap().push(((i as f32 * 0.3).sin().abs() * 0.3 + 0.02) * ((i as f32 * 0.05).sin().abs()));
                }
                *s.lock().unwrap() = Ok(false);
            });
            t
        }
    }
    pub fn devices(speakers: bool) -> Vec<(String, String)> {
        vec![("a".into(), if speakers { "Headphones (USB)" } else { "HyperX QuadCast" }.into())]
    }
    pub fn encoders() -> Vec<String> {
        vec!["NVIDIA H.264 Encoder MFT".into()]
    }
    pub fn codecs() -> Vec<(crate::codec::Codec, bool)> {
        use crate::codec::Codec::*;
        vec![(H264, true), (Hevc, false), (Av1, true)]
    }
    pub fn pick_music() -> Option<PathBuf> {
        Some("C:/Music/Synthwave.mp3".into())
    }
    pub fn movie(m: &crate::montage::Movie, to: &Path, progress: &(dyn Fn(f32) -> bool + Sync)) -> Result<(), String> {
        export(m.items[0].l.clone(), &Plan::whole(&m.items[0].l), to, progress)
    }
    pub fn clear_cache() -> u64 {
        12_400_000
    }
    pub fn pick_save(_: &Path) -> Option<PathBuf> {
        None
    }
    pub fn running_apps() -> Vec<(String, String)> {
        vec![("eldenring.exe".into(), "ELDEN RING".into())]
    }
    pub fn screen() -> (u32, u32) {
        (1920, 1080)
    }
    pub fn monitors() -> Vec<String> {
        vec!["1: 1920x1080".into(), "2: 2560x1440".into()]
    }
    pub fn copy_files(_: &[PathBuf]) -> Result<(), String> {
        Ok(())
    }
    pub fn autostart() -> bool {
        true
    }
    pub fn pick_folder() -> Option<String> {
        None
    }
    pub fn free_space(_: &Path) -> Option<u64> {
        Some(412_000_000_000)
    }
    pub fn local(t: std::time::SystemTime) -> [u16; 5] {
        let s = crate::store::unix(t) as i64;
        let z = s / 86_400 + 719_468;
        let (era, doe) = (z / 146_097, z % 146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = yoe + era * 400 + (m <= 2) as i64;
        [y as u16, m as u16, (doy - (153 * mp + 2) / 5 + 1) as u16, (s / 3600 % 24) as u16, (s / 60 % 60) as u16]
    }
    pub fn command(_: Command) {}
    pub fn start_recorder() {}
    pub fn open(_: &Path) {}
    pub fn reveal(_: &Path) {}
    pub fn set_autostart(_: bool, _: bool) {}
    pub fn self_test() {}
    pub fn show_log() {}
    pub fn from_store() -> bool {
        false
    }
    pub fn stream_deck() -> (bool, Option<PathBuf>) {
        (std::env::var_os("OUTSAVE_NO_DECK").is_none(), Some("OutSave.streamDeckPlugin".into()))
    }
    pub fn fivem_resource() -> Option<PathBuf> {
        Some("OutSave-FiveM.zip".into())
    }
    pub fn webhook(_: &str) -> Result<(String, String), String> {
        std::thread::sleep(Duration::from_millis(400));
        Ok(("Captain Hook".into(), String::new()))
    }
    pub fn send_clip(_: &str, _: &Path, _: &str, _: &str, progress: &(dyn Fn(f32) -> bool + Sync)) -> Result<Option<String>, String> {
        for i in 0..30 {
            std::thread::sleep(Duration::from_millis(100));
            if !progress(i as f32 / 30.0) {
                return Err("cancelled".into());
            }
        }
        if std::env::var_os("OUTSAVE_SEND_FAIL").is_some() { Err(crate::send::problem(413)) } else { Ok(Some("https://discord.com/channels/1/2/3".into())) }
    }
    pub fn temp_clip() -> PathBuf {
        root().join("wysylka.mp4")
    }
    pub fn thread_init() {}
}
#[cfg(not(windows))]
pub use fake::*;
