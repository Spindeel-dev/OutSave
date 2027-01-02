//! Ikona przy zegarze, skrót klawiszowy i wykrywanie gry.
use crate::i18n::{self, t, tf};
use super::{audio::Controls, capture::Target, config_path, engine::{self, Engine}, local_time, log, log_path, now, shell::{self, clips_folder}, wide};
use super::{discord::Presence, overlay::{Overlay, Place}};
use crate::discord::{self, Activity};
use crate::{cs2, fivem::{self, Ask}};
use crate::update::{self as upd, Release};
use crate::toast::{Mark, Toast, GREY, RED};
use egui_phosphor::regular as icon;
use crate::{config::{self, Config, Key}, record::{self, Msg}, store, ui::sys::Command, TICKS_PER_SEC};
use anyhow::Result;
use std::{cell::RefCell, path::PathBuf, sync::{atomic::Ordering::Relaxed, mpsc, Arc}};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{
            Com::{CoInitializeEx, COINIT_APARTMENTTHREADED},
            LibraryLoader::GetModuleHandleW,
            Threading::*,
        },
        UI::{
            HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
            Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT},
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
};

const WM_TRAY: u32 = WM_APP + 1;
const WM_SAVED: u32 = WM_APP + 2;
const BALLOON_CLICK: u32 = WM_USER + 5;
const WM_CLEANED: u32 = WM_APP + 3;
const WM_UPDATE: u32 = WM_APP + 4;
const WM_FIVEM: u32 = WM_APP + 5;
/// Co tyle sprawdzamy kosz, limit i wolne miejsce.
const CLEAN_EVERY: i64 = 15 * 60 * TICKS_PER_SEC;

const M_SAVE: usize = 1;
const M_PAUSE: usize = 2;
const M_FOLDER: usize = 3;
const M_WINDOW: usize = 4;
const M_QUIT: usize = 5;
const M_RECORD: usize = 6;

/// Gra, dla której nagrywamy. Uchwyt procesu w `win` pozwala zauważyć jej zamknięcie.
struct Game {
    /// Klucz ustawień tej gry.
    key: String,
    win: shell::WindowInfo,
    monitor: isize,
    name: String,
}

/// Trwające nagranie ekranu.
struct Recording {
    tx: mpsc::Sender<Msg>,
    started: i64,
    /// Suma zakończonych pauz i początek trwającej.
    paused: i64,
    pause_from: Option<i64>,
}
impl Recording {
    fn seconds(&self) -> i64 {
        (self.pause_from.unwrap_or_else(now) - self.started - self.paused) / TICKS_PER_SEC
    }
}

struct App {
    hwnd: HWND,
    cfg: Config,
    /// Ustawienia z poprawkami dla bieżącej gry; z nimi pracuje silnik.
    live: Config,
    engine: Option<Engine>,
    game: Option<Game>,
    paused: bool,
    retry_at: i64,
    shown_error: String,
    icons: [HICON; 2],
    taskbar_created: u32,
    last_clip: Option<PathBuf>,
    saving: u32,
    hotkey_off_until: i64,
    title: String,
    controls: Arc<Controls>,
    rec: Option<Recording>,
    /// Zmiana ustawień w trakcie nagrania ekranu czeka na jego koniec.
    restart_later: bool,
    keys_on: Vec<Key>,
    /// Zajęte skróty, o których już powiedzieliśmy.
    keys_busy: Vec<String>,
    overlay: Option<Overlay>,
    overlay_on: bool,
    presents: (i64, u32),
    fps: u32,
    clean_at: i64,
    cleaning: bool,
    low_disk: bool,
    presence: Presence,
    /// Co jest pokazane na Discordzie i od kiedy.
    session: (String, u64),
    /// Następne sprawdzenie GitHuba i pobrana nowsza wersja.
    update_at: i64,
    checking: bool,
    update: Option<Release>,
    server: Option<fivem::Server>,
    asked: fivem::Queue,
    /// Włączone w ustawieniach, gdy ostatnio sprawdzaliśmy: (FiveM, CS2).
    links: (bool, bool),
    /// Hasło z pliku w folderze CS2.
    cs2_key: Arc<std::sync::Mutex<String>>,
    rounds: cs2::Watcher,
}

/// Prośba z serwera FiveM i droga na odpowiedź.
struct Asked(Ask, mpsc::Sender<fivem::Answer>);

struct Cleaned {
    files: usize,
    free: Option<u64>,
}

struct Saved {
    screen: bool,
    /// Nazwa od serwera FiveM.
    note: String,
    result: Result<(PathBuf, f64, u64), String>,
}

thread_local!(static APP: RefCell<Option<App>> = const { RefCell::new(None) });

fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

pub fn message(text: &str, icon: MESSAGEBOX_STYLE) {
    unsafe {
        MessageBoxW(None, PCWSTR(wide(text).as_ptr()), w!("OutSave"), icon | MB_OK | MB_SETFOREGROUND);
    }
}

/// Logo jako ikona przy zegarze: w kolorze = nagrywa, szare = czeka.
fn tray_icon(active: bool) -> HICON {
    let (w, h, mut px) = crate::ui::embedded(include_bytes!("../../assets/tray.png"));
    for p in px.chunks_exact_mut(4) {
        if active {
            p.swap(0, 2);
        } else {
            p[..3].fill(170);
        }
    }
    let mask = vec![0u8; w.div_ceil(16) * 2 * h];
    unsafe { CreateIcon(None, w as i32, h as i32, 1, 32, mask.as_ptr(), px.as_ptr()).unwrap_or_default() }
}

fn copy_text(dst: &mut [u16], s: &str) {
    let n = dst.len() - 1;
    let mut v: Vec<u16> = s.encode_utf16().take(n).collect();
    if v.last().is_some_and(|c| (0xD800..0xDC00).contains(c)) {
        v.pop();
    }
    dst.fill(0);
    dst[..v.len()].copy_from_slice(&v);
}

/// Gra na pierwszym planie, jeśli jest włączona w ustawieniach.
fn foreground_game(cfg: &Config, known: Option<&Game>) -> Option<Game> {
    unsafe {
        let hwnd = GetForegroundWindow();
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || known.is_some_and(|g| g.win.pid == pid) {
            return None;
        }
        let win = shell::window_info(hwnd)?;
        let (key, name) = cfg.find_game(&win.exe, &win.class, &win.title)?;
        Some(Game { key, win, monitor: MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY).0 as isize, name })
    }
}

impl App {
    fn notify(&self, action: NOTIFY_ICON_MESSAGE, balloon: Option<(&str, &str, bool)>) {
        let mut d = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: self.icons[self.engine.is_some() as usize],
            ..Default::default()
        };
        copy_text(&mut d.szTip, &format!("OutSave: {}", self.tip()));
        if let Some((title, text, error)) = balloon {
            d.uFlags |= NIF_INFO;
            d.dwInfoFlags = NIIF_NOSOUND | if error { NIIF_WARNING } else { NIIF_INFO };
            copy_text(&mut d.szInfoTitle, title);
            copy_text(&mut d.szInfo, text);
        }
        unsafe {
            let _ = Shell_NotifyIconW(action, &d);
        }
    }

    fn balloon(&self, title: &str, text: &str, error: bool) {
        log(&format!("{title}: {text}"));
        self.notify(NIM_MODIFY, Some((title, text, error)));
    }

    fn tip(&self) -> String {
        match self.status() {
            ('N', what) => tf("recording {0}. {1} saves a clip ({2}).", &[format!("{what}"), format!("{}", self.cfg.skrot), self.live.length_text()]),
            (_, text) => text,
        }
    }

    /// Litera stanu dla okna i opis dla człowieka.
    fn status(&self) -> (char, String) {
        match (&self.engine, &self.game) {
            _ if self.saving > 0 => ('Z', t("A long clip can take a while to save.").into()),
            _ if !self.cfg.bufor && self.rec.is_none() => ('D', t("The replay buffer is off.").into()),
            _ if self.paused => ('W', t("Recording is paused.").into()),
            (Some(_), g) => ('N', g.as_ref().map_or(t("Whole screen").into(), |g| g.name.clone())),
            (None, _) if !self.shown_error.is_empty() => ('B', self.shown_error.clone()),
            _ => ('C', t("Start one of the selected games.").into()),
        }
    }

    /// Okno programu czyta stan z tytułu naszego ukrytego okna.
    fn publish(&mut self) {
        let (k, text) = self.status();
        let t = format!("{k}|{text}");
        if t != self.title {
            let w = wide(&t);
            unsafe {
                let _ = SetWindowTextW(self.hwnd, PCWSTR(w.as_ptr()));
            }
            self.title = t;
            self.notify(NIM_MODIFY, None);
        }
    }

    fn command(&mut self, c: usize) {
        if c == Command::Save as usize {
            self.save();
        } else if c == Command::Pause as usize {
            self.pause();
        } else if c == Command::Reload as usize {
            self.reload();
        } else if c == Command::RecordStart as usize {
            self.record();
        } else if c == Command::RecordStop as usize {
            self.stop_recording();
        } else if c == Command::RecordPause as usize {
            self.pause_recording();
        } else if c == Command::Mic as usize {
            self.key(Key::Mic);
        } else if c == Command::Sound as usize {
            self.key(Key::Sound);
        } else if c == Command::Shot as usize {
            self.screenshot();
        } else if c == Command::Show as usize {
            shell::show_window();
        } else if c == Command::Update as usize {
            self.install_update(true);
        } else if c == Command::CheckUpdate as usize {
            self.check_update();
        } else if c == Command::HotkeyOff as usize {
            // Okno czeka na nowy skrót. Limit czasu na wypadek, gdyby nigdy go nie oddało.
            self.hotkey_off_until = now() + 30 * TICKS_PER_SEC;
            self.release_keys();
        } else if c == Command::HotkeyOn as usize && self.hotkey_off_until != 0 {
            self.hotkey_off_until = 0;
            self.update_keys();
        }
        self.publish();
    }

    fn key(&mut self, k: Key) {
        match k {
            Key::Save => self.save(),
            Key::Start => self.record(),
            Key::Stop => self.stop_recording(),
            Key::Pause if self.rec.is_some() => self.pause_recording(),
            Key::Pause => self.pause(),
            Key::Shot => self.screenshot(),
            Key::Mic => {
                let on = !self.controls.mic_muted.fetch_xor(true, Relaxed);
                self.flash(if on { t("Microphone muted") } else { t("Microphone on") }, "", Mark::Icon(if on { icon::MICROPHONE_SLASH } else { icon::MICROPHONE }));
            }
            Key::Sound => {
                let on = !self.controls.sound_muted.fetch_xor(true, Relaxed);
                self.flash(if on { t("Game sound muted") } else { t("Game sound on") }, "", Mark::Icon(if on { icon::SPEAKER_X } else { icon::SPEAKER_HIGH }));
            }
            Key::Overlay => self.overlay_on = !self.overlay_on,
            Key::Library => shell::show_window(),
        }
        self.publish();
        self.draw_overlay();
    }

    fn release_keys(&mut self) {
        for k in self.keys_on.drain(..) {
            unsafe {
                let _ = UnregisterHotKey(Some(self.hwnd), k as i32 + 1);
            }
        }
    }

    /// Czy gracz jest teraz w grze (na pierwszym planie), a nie np. w przeglądarce.
    fn in_game(&self) -> bool {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
        self.game.as_ref().is_some_and(|g| g.win.pid == pid)
    }

    /// Skróty inne niż zapis i start zabieramy systemowi tylko na czas gry albo nagrania ekranu.
    fn update_keys(&mut self) {
        if self.hotkey_off_until != 0 {
            return;
        }
        let playing = self.in_game();
        for k in Key::ALL {
            let useful = match k {
                Key::Stop => self.rec.is_some(),
                _ => k.everywhere() || playing || self.rec.is_some() && k == Key::Pause,
            };
            let on = self.keys_on.contains(&k);
            if useful == on {
                continue;
            }
            if on {
                self.keys_on.retain(|x| *x != k);
                unsafe {
                    let _ = UnregisterHotKey(Some(self.hwnd), k as i32 + 1);
                }
                continue;
            }
            let text = self.cfg.key(k).to_string();
            let Ok(h) = config::parse_hotkey(&text) else { continue };
            // Zajętego skrótu nie próbujemy co sekundę: zostaje na liście aż do zmiany stanu.
            self.keys_on.push(k);
            if unsafe { RegisterHotKey(Some(self.hwnd), k as i32 + 1, HOT_KEY_MODIFIERS(h.mods) | MOD_NOREPEAT, h.vk) }.is_err() {
                // Skróty wracają przy każdym przełączeniu okna, a jedno powiadomienie wystarczy.
                if !self.keys_busy.contains(&text) {
                    self.balloon(t("Shortcut in use"), &tf("{0} is used by another app. Change it in settings.", &[text.clone()]), true);
                    self.keys_busy.push(text);
                }
            }
        }
    }

    fn pause(&mut self) {
        self.paused = !self.paused;
        if self.paused && self.rec.is_none() {
            self.stop();
        }
        let (text, i) = if self.paused { (t("Recording paused"), icon::PAUSE) } else { (t("Recording resumed"), icon::PLAY) };
        self.flash(text, "", Mark::Icon(i));
        self.tick();
    }

    /// Powiadomienie w rogu ekranu, w stylu nakładki.
    fn toast(&mut self, title: &str, sub: &str, mark: Mark) {
        let Some(place) = self.place() else { return };
        if self.overlay.is_none() {
            self.overlay = Overlay::new();
        }
        if let Some(o) = &mut self.overlay {
            o.toast(&Toast { title: title.into(), sub: sub.into(), mark }, crate::ui::accent_rgb(&self.cfg.akcent), place);
        }
    }
    /// Potwierdzenie skrótu; znika razem z wyłączoną nakładką.
    fn flash(&mut self, title: &str, sub: &str, mark: Mark) {
        if self.cfg.nakladka {
            self.toast(title, sub, mark);
        }
    }

    /// Ekran gry, a bez gry ten z aktywnym oknem.
    fn place(&self) -> Option<Place> {
        let monitor = self.game.as_ref().map_or_else(|| unsafe { MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY) }, |g| HMONITOR(g.monitor as _));
        let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        unsafe { GetMonitorInfoW(monitor, &mut m) }.as_bool().then_some(Place { monitor: m.rcMonitor, corner: self.cfg.pozycja_nakladki })
    }

    fn screenshot(&mut self) {
        let Some(e) = &self.engine else { return count(false) };
        let dir = clips_folder(&self.cfg).join(store::SHOTS);
        let name = engine::stamped(self.game.as_ref().map_or(t("Screen"), |g| g.name.as_str()));
        if let Err(e) = std::fs::create_dir_all(&dir) {
            count(false);
            return self.balloon(t("Screenshot not saved"), &e.to_string(), true);
        }
        e.screenshot(dir.join(format!("{name}.png")));
        count(true);
        self.flash(t("Screenshot saved"), "", Mark::Icon(icon::CAMERA));
    }

    fn record(&mut self) {
        if self.rec.is_some() {
            return;
        }
        if self.engine.is_none() {
            let target = self.game.as_ref().map_or(Target::Index(self.cfg.monitor), |g| Target::Monitor(g.monitor));
            match Engine::start(&self.live, target, &self.controls) {
                Ok(e) => self.engine = Some(e),
                Err(e) => return self.balloon(t("Recording didn't start"), &format!("{e:#}"), true),
            }
        }
        let Some(e) = &self.engine else { return };
        let dir = clips_folder(&self.cfg).join(store::SCREENS);
        let path = crate::edit::free_name(&dir, &engine::stamped(store::SCREEN_PREFIX));
        let (tx, rx) = mpsc::channel();
        e.ring.lock().unwrap().attach(tx.clone());
        let (names, hwnd) = (e.names.clone(), self.hwnd.0 as isize);
        self.saving += 1;
        std::thread::spawn(move || {
            let result = record::run(rx, &path, &names).map(|s| {
                let n = std::fs::metadata(&path).map_or(0, |m| m.len());
                (path, s, n)
            });
            post(hwnd, WM_SAVED, Saved { screen: true, note: String::new(), result: result.map_err(|e| format!("{e:#}")) });
        });
        self.rec = Some(Recording { tx, started: now(), paused: 0, pause_from: None });
        log("screen recording started");
        let stop = self.cfg.key(Key::Stop).to_string();
        let sub = if stop.is_empty() { String::new() } else { tf("{0} stops recording", &[stop]) };
        self.flash(t("Screen recording started"), &sub, Mark::Icon(icon::RECORD));
        self.beep();
        self.update_keys();
    }

    fn pause_recording(&mut self) {
        let Some(r) = &mut self.rec else { return };
        let text = match r.pause_from.take() {
            Some(from) => {
                r.paused += now() - from;
                t("Recording resumed")
            }
            None => {
                r.pause_from = Some(now());
                t("Recording paused")
            }
        };
        let _ = r.tx.send(Msg::Pause(r.pause_from.is_some()));
        let i = if self.rec.as_ref().is_some_and(|r| r.pause_from.is_some()) { icon::PAUSE } else { icon::PLAY };
        self.flash(text, "", Mark::Icon(i));
    }

    fn stop_recording(&mut self) {
        let Some(r) = self.rec.take() else { return };
        log(&format!("screen recording stopped after {} s", r.seconds()));
        // Bufor dalej wysyła pakiety jeszcze przez chwilę, żeby doszła końcówka dźwięku.
        let _ = r.tx.send(Msg::Finish);
        self.beep();
        if std::mem::take(&mut self.restart_later) || !self.wanted() {
            // Dźwięk spóźnia się o ułamek sekundy, więc silnik zatrzymujemy dopiero po nim.
            std::thread::sleep(std::time::Duration::from_millis(350));
            self.stop();
            self.retry_at = 0;
        }
        self.update_keys();
    }

    /// Początek i koniec nagrania ekranu.
    fn beep(&self) {
        if self.cfg.dzwiek_po_zapisie {
            unsafe {
                let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(MB_OK);
            }
        }
    }

    /// Czy bufor powtórek ma teraz działać.
    fn wanted(&self) -> bool {
        self.cfg.bufor && !self.paused && (self.cfg.zawsze || self.game.is_some())
    }

    fn draw_overlay(&mut self) {
        let t0 = now();
        if let Some(e) = &self.engine {
            let n = e.stats.presents.load(Relaxed);
            let dt = t0 - self.presents.0;
            if dt >= 9 * TICKS_PER_SEC / 10 {
                self.fps = (n.wrapping_sub(self.presents.1) as i64 * TICKS_PER_SEC / dt).clamp(0, 999) as u32;
                self.presents = (t0, n);
            }
        }
        let s = shell::own_telemetry();
        s.mic_muted.store(self.controls.mic_muted.load(Relaxed) as u32, Relaxed);
        s.sound_muted.store(self.controls.sound_muted.load(Relaxed) as u32, Relaxed);
        s.rec.store(self.rec.as_ref().map_or(0, |r| if r.pause_from.is_some() { 2 } else { 1 }), Relaxed);
        s.rec_seconds.store(self.rec.as_ref().map_or(0, |r| r.seconds() as u32), Relaxed);

        let show = self.cfg.nakladka && self.overlay_on && self.in_game();
        if self.overlay.is_none() {
            if !show {
                return;
            }
            self.overlay = Overlay::new();
        }
        let Some(place) = self.place() else { return };
        let mut text = match &self.rec {
            Some(r) => format!("REC {}:{:02}", r.seconds() / 60, r.seconds() % 60),
            None if self.engine.is_some() => self.live.length_text(),
            _ => t("Paused").into(),
        };
        let dot = if self.rec.is_some() { RED } else if self.engine.is_some() { crate::ui::accent_rgb(&self.cfg.akcent) } else { GREY };
        if self.controls.mic_muted.load(Relaxed) && self.cfg.mikrofon {
            text += &format!("   {}", t("mic off"));
        }
        if self.cfg.licznik_fps && self.engine.is_some() {
            text += &format!("   {} FPS", self.fps);
        }
        if let Some(o) = &mut self.overlay {
            o.chip(show.then_some((dot, text)), place);
        }
    }

    /// Kosz starszy niż 30 dni, limit miejsca i ostrzeżenie o pełnym dysku. Praca na dysku w osobnym wątku.
    fn clean(&mut self) {
        if self.cleaning {
            return;
        }
        self.cleaning = true;
        self.clean_at = now() + CLEAN_EVERY;
        let (cfg, hwnd) = (self.cfg.clone(), self.hwnd.0 as isize);
        std::thread::spawn(move || {
            let dir = clips_folder(&cfg);
            let stars = store::load_stars(&config_path().with_file_name("ulubione.txt"));
            let list = store::to_clean(&cfg, &dir, &stars, shell::free_space(&dir), std::time::SystemTime::now());
            let mut files = 0;
            for p in list {
                match std::fs::remove_file(&p) {
                    Ok(()) => {
                        log(&format!("removed {}", p.display()));
                        files += 1;
                    }
                    Err(e) => log(&format!("can't remove {}: {e}", p.display())),
                }
            }
            post(hwnd, WM_CLEANED, Cleaned { files, free: shell::free_space(&dir) });
        });
    }

    fn cleaned(&mut self, c: Cleaned) {
        self.cleaning = false;
        if c.files > 0 {
            log(&format!("cleaning: {} files", c.files));
        }
        let low = c.free.is_some_and(|f| f < store::LOW_DISK);
        if low && !self.low_disk && self.cfg.powiadomienie_dysk {
            let left = c.free.unwrap_or(0) as f64 / 1e9;
            self.balloon(t("Low disk space"), &tf("{0} GB left on the drive with your clips.", &[format!("{left:.1}")]), true);
        }
        self.low_disk = low;
    }

    fn stop(&mut self) {
        self.engine = None;
    }

    fn tick(&mut self) {
        if self.hotkey_off_until != 0 && now() > self.hotkey_off_until {
            self.hotkey_off_until = 0;
        }
        self.watch();
        self.update_keys();
        if now() > self.clean_at {
            self.clean();
        }
        self.publish();
        self.draw_overlay();
        self.show_on_discord();
        self.keep_updated();
        self.server_clips();
    }

    /// Przechodzi na ustawienia bieżącej gry. Bufor zaczyna się od nowa tylko, gdy zmienia się obraz albo dźwięk.
    fn settle(&mut self) {
        let new = self.game.as_ref().map_or_else(|| self.cfg.clone(), |g| self.cfg.for_game(&g.key));
        let restart = self.live.needs_restart(&new);
        self.live = new;
        shell::own_telemetry().seconds.store(self.live.sekundy, Relaxed);
        if restart && self.rec.is_some() {
            self.restart_later = true;
        } else if restart {
            self.stop();
            self.retry_at = 0;
            self.shown_error.clear();
        } else if let Some(e) = &self.engine {
            e.ring.lock().unwrap().set_seconds(self.live.sekundy);
        }
    }

    /// Łącze dla serwerów FiveM i CS2 działa tylko po włączeniu któregoś w ustawieniach.
    fn listen(&mut self) {
        let want = (self.cfg.fivem, self.cfg.cs2);
        let on = want.0 || want.1;
        if want == self.links && on == self.server.is_some() {
            return;
        }
        let was = std::mem::replace(&mut self.links, want);
        let tell = shell::own_telemetry();
        if !on {
            self.server = None;
        }
        if was != want {
            self.asked.clear();
            self.rounds = Default::default();
        }
        if was.1 != want.1 {
            tell.cs2.store(cs2::OFF, Relaxed);
            let key = self.cs2_key.clone();
            // Biblioteka Steama może być na uśpionym dysku, więc nie czekamy na nią.
            std::thread::spawn(move || {
                let (k, state) = shell::cs2_setup(want.1);
                *key.lock().unwrap() = k;
                shell::own_telemetry().cs2.store(state, Relaxed);
            });
        }
        let mut busy = false;
        if on && self.server.is_none() {
            let hwnd = self.hwnd.0 as isize;
            let ask = move |a| {
                let (tx, rx) = mpsc::channel();
                post(hwnd, WM_FIVEM, Asked(a, tx));
                rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap_or(Err("OutSave is busy"))
            };
            match fivem::Server::start(fivem::PORT, ask) {
                Ok(s) => self.server = Some(s),
                Err(e) => {
                    // Próbujemy co sekundę, a mówimy raz.
                    busy = true;
                    if was != want {
                        log(&format!("connection for FiveM and CS2: {e:#}"));
                    }
                }
            }
        }
        tell.fivem.store(if busy { fivem::BUSY } else if want.0 { fivem::READY } else { fivem::OFF }, Relaxed);
    }

    fn ask(&mut self, a: Ask) -> fivem::Answer {
        if let Ask::Cs2(body) = a {
            return self.round(&body);
        }
        if !self.cfg.fivem {
            return Err("turned off in OutSave");
        }
        shell::own_telemetry().fivem.store(fivem::HEARD, Relaxed);
        if self.game.as_ref().is_none_or(|g| g.key != "fivem") {
            return Err("FiveM isn't the game being recorded");
        }
        if self.engine.is_none() {
            return Err("not recording");
        }
        match a {
            Ask::Cs2(_) => Ok(()),
            Ask::Ping => Ok(()),
            Ask::Clip { reason, delay } => self.asked.add(now() / TICKS_PER_SEC, reason, delay),
        }
    }

    /// Stan rundy z CS2. Liczy się tylko wtedy, gdy nagrywamy CS2.
    fn round(&mut self, body: &[u8]) -> fivem::Answer {
        let info = cs2::parse(body, &self.cs2_key.lock().unwrap()).filter(|_| self.cfg.cs2).ok_or("wrong token")?;
        shell::own_telemetry().cs2.store(cs2::HEARD, Relaxed);
        if self.engine.is_some() && self.game.as_ref().is_some_and(|g| g.key == "cs2") {
            self.rounds.update(&info, now() / TICKS_PER_SEC, self.cfg.cs2_od as i64);
        }
        Ok(())
    }

    fn server_clips(&mut self) {
        self.listen();
        if self.links.1 {
            let (t, least, buffer) = (now() / TICKS_PER_SEC, self.cfg.cs2_od as i64, self.live.sekundy as i64);
            if let Some(name) = self.rounds.due(t, least, buffer) {
                let _ = self.asked.add(t, name, 0);
            }
        }
        if let Some(reason) = self.asked.due(now() / TICKS_PER_SEC) {
            if self.engine.is_some() {
                log("automatic clip");
                self.save_as(reason);
            }
        }
    }

    /// Sprawdza co 12 godzin, a instaluje dopiero wtedy, gdy nikomu to nie przeszkodzi.
    fn keep_updated(&mut self) {
        if !self.cfg.aktualizacje || shell::from_store() {
            return;
        }
        if now() > self.update_at {
            self.check_update();
        }
        let Some(r) = &self.update else { return };
        // Bez listy gier bufor działa zawsze, więc czekamy, aż nikogo nie ma przy komputerze.
        let quiet = self.game.is_none() && (!self.cfg.zawsze || shell::away_seconds() > 600);
        if quiet && super::update::installed() && super::update::tried() != Some(r.version) && !shell::window_open() {
            self.install_update(false);
        }
    }

    fn check_update(&mut self) {
        self.update_at = now() + 12 * 3600 * TICKS_PER_SEC;
        if self.checking || shell::from_store() {
            return;
        }
        self.checking = true;
        let hwnd = self.hwnd.0 as isize;
        std::thread::spawn(move || post(hwnd, WM_UPDATE, super::update::check().map_err(|e| format!("{e:#}"))));
    }

    fn update_checked(&mut self, r: Result<Option<Release>, String>) {
        self.checking = false;
        let state = match r {
            Ok(None) => {
                self.update = None;
                upd::NEWEST
            }
            Ok(Some(r)) => {
                log(&format!("update: {} is available", r.version));
                self.update = Some(r);
                if super::update::installed() { upd::READY } else { upd::AVAILABLE }
            }
            Err(e) => {
                // Bez internetu nie ma o czym powiadamiać; spróbujemy za godzinę.
                log(&format!("update: {e}"));
                self.update_at = now() + 3600 * TICKS_PER_SEC;
                if self.update.is_some() && super::update::installed() { upd::READY } else { upd::FAILED }
            }
        };
        shell::own_telemetry().update.store(state, Relaxed);
    }

    fn install_update(&mut self, window: bool) {
        if self.rec.is_some() || self.saving > 0 {
            return;
        }
        let Some(r) = self.update.clone().filter(|_| super::update::installed()) else { return };
        if let Err(e) = super::update::install(&r, window) {
            log(&format!("update: {e:#}"));
            self.update = None;
            shell::own_telemetry().update.store(upd::FAILED, Relaxed);
        }
    }

    /// Status na profilu: tylko gdy coś się nagrywa i tylko za zgodą z ustawień.
    fn show_on_discord(&mut self) {
        let id = self.cfg.discord_app();
        let state = match (&self.rec, &self.engine) {
            _ if id.is_empty() => None,
            (Some(r), _) if r.pause_from.is_some() => Some(t("Screen recording paused").to_string()),
            (Some(_), _) => Some(t("Recording the screen").to_string()),
            (None, Some(_)) => Some(t("Clipping with OutSave").to_string()),
            _ => None,
        };
        let game = self.game.as_ref().filter(|_| self.cfg.profil_gra);
        let details = game.map_or(String::new(), |g| g.name.clone());
        let icon = game.and_then(|g| discord::game_icon(&g.key));
        let activity = state.map(|state| {
            // Czas liczy się od początku gry albo nagrania ekranu, a nie od każdej zmiany opisu.
            let key = format!("{}|{}", self.game.as_ref().map_or("", |g| &g.name), self.rec.is_some());
            if self.session.0 != key {
                self.session = (key, store::unix(std::time::SystemTime::now()));
            }
            Activity { details, state, icon, start: self.session.1, link: self.cfg.profil_link }
        });
        if activity.is_none() {
            self.session.0.clear();
        }
        self.presence.set(id, activity);
    }

    fn watch(&mut self) {
        if let Some(e) = self.engine.as_ref().and_then(|e| e.error()) {
            // Zniknięcie silnika zamyka też plik nagrania ekranu z tym, co już jest.
            self.stop();
            self.rec = None;
            self.retry_at = now() + 5 * TICKS_PER_SEC;
            if e != self.shown_error {
                self.balloon(t("Recording stopped"), &e, true);
                self.shown_error = e;
            }
        }
        if self.paused && self.rec.is_none() {
            return;
        }
        let recording = self.rec.is_some();
        let always = self.cfg.zawsze;
        if !always {
            unsafe {
                if self.game.as_ref().is_some_and(|g| WaitForSingleObject(g.win.process, 0) == WAIT_OBJECT_0) {
                    log("game closed");
                    if !recording {
                        self.stop();
                    } else {
                        let stop = self.cfg.key(Key::Stop).to_string();
                        let sub = if stop.is_empty() { String::new() } else { tf("{0} stops recording", &[stop]) };
                        self.toast(t("Still recording the screen"), &sub, Mark::Icon(icon::RECORD));
                    }
                    self.game = None;
                    self.controls.game_pid.store(0, Relaxed);
                    self.shown_error.clear();
                    self.asked.clear();
                    self.rounds = Default::default();
                    self.settle();
                }
            }
            if let Some(g) = foreground_game(&self.cfg, self.game.as_ref()) {
                log(&format!("game detected: {}", g.name));
                // Launcher i właściwa gra to osobne procesy; bufor czyścimy tylko przy innym monitorze.
                if self.game.as_ref().is_some_and(|o| o.monitor != g.monitor) && !recording {
                    self.stop();
                }
                self.controls.game_pid.store(g.win.pid, Relaxed);
                shell::save_game_icon(&g.name, &g.win.path);
                self.game = Some(g);
                self.settle();
            }
        }
        if self.engine.is_none() && self.wanted() && now() >= self.retry_at {
            let target = self.game.as_ref().map_or(Target::Index(self.cfg.monitor), |g| Target::Monitor(g.monitor));
            match Engine::start(&self.live, target, &self.controls) {
                Ok(e) => self.engine = Some(e),
                Err(e) => log(&format!("ERROR starting: {e:#}")),
            }
        }
        // Po 10 s bez błędu kolejny taki sam błąd znowu zasługuje na powiadomienie.
        if self.engine.is_some() && now() > self.retry_at + 10 * TICKS_PER_SEC {
            self.shown_error.clear();
        }
    }

    fn save(&mut self) {
        self.save_as(String::new());
    }

    fn save_as(&mut self, note: String) {
        let Some(e) = &self.engine else {
            count(false);
            let why = if !self.cfg.bufor { t("The replay buffer is off.") } else if self.paused { t("Recording is paused.") } else { t("None of the selected games has been detected yet.") };
            return self.toast(t("Nothing to save"), why, Mark::Fail);
        };
        let Some(clip) = e.snapshot() else {
            count(false);
            return self.toast(t("Nothing to save"), t("Recording has just started, try again in a moment."), Mark::Fail);
        };
        let names = e.names.clone();
        let game = match &self.game {
            Some(g) => g.name.clone(),
            // Przy nagrywaniu wszystkiego też wkładamy klip do folderu gry, jeśli ją znamy.
            None => foreground_game(&self.cfg, None).map_or(t("Screen").into(), |g| g.name.clone()),
        };
        let path = engine::clip_path(&clips_folder(&self.cfg), &game, self.cfg.grupuj, &note);
        if self.cfg.dzwiek_po_zapisie {
            super::audio::clip_saved();
        }
        self.saving += 1;
        self.publish();
        let hwnd = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let result = crate::edit::save(&clip, &names, &path).map(|n| (path, clip.seconds(), n)).map_err(|e| format!("{e:#}"));
            post(hwnd, WM_SAVED, Saved { screen: false, note, result });
        });
    }

    fn saved(&mut self, s: Saved) {
        self.saving = self.saving.saturating_sub(1);
        self.publish();
        count(s.result.is_ok());
        match s.result {
            Ok((path, sec, bytes)) => {
                let height = std::fs::File::open(&path).ok().and_then(|mut f| crate::mp4::probe(&mut f)).map_or(0, |p| p.1);
                let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                self.last_clip = Some(path);
                self.clean();
                if !self.cfg.powiadomienie_klip {
                    return log(&format!("saved {name}"));
                }
                log(&format!("saved {name}, {:.0} MB", bytes as f64 / 1e6));
                let long = if sec < 60.0 { format!("{sec:.0} s") } else { crate::ui::clock(sec.round()) };
                let mut about: Vec<String> = (!s.note.is_empty()).then_some(s.note).into_iter().collect();
                about.push(long);
                about.extend((height > 0).then(|| format!("{height}p")));
                about.push(format!("{} FPS", self.live.fps));
                self.toast(if s.screen { t("Screen recording saved") } else { t("Clip saved") }, &about.join("  •  "), Mark::Done);
            }
            Err(e) => {
                let title = if s.screen { t("Recording not saved") } else { t("Clip not saved") };
                self.toast(title, &e, Mark::Fail);
                self.balloon(title, &e, true);
            }
        }
    }

    fn reload(&mut self) {
        let c = match Config::load(&config_path()) {
            Ok(c) => c,
            Err(e) => return self.balloon(t("Settings have an error"), &tf("{0}. The previous ones stay active.", &[format!("{e:#}")]), true),
        };
        let hotkey = Key::ALL.iter().any(|k| self.cfg.key(*k) != c.key(*k));
        let auto = self.cfg.start_w_tle != c.start_w_tle;
        i18n::set(&c.jezyk);
        self.cfg = c;
        if auto && shell::autostart() {
            shell::set_autostart(true, self.cfg.start_w_tle);
        }
        // Gra mogła zostać odznaczona na liście.
        if self.cfg.zawsze || self.game.as_ref().is_some_and(|g| self.cfg.find_game(&g.win.exe, &g.win.class, &g.win.title).is_none_or(|f| f.0 != g.key)) {
            if !self.cfg.zawsze && self.rec.is_none() {
                self.stop();
            }
            self.game = None;
        }
        self.settle();
        if hotkey {
            self.hotkey_off_until = 0;
            self.release_keys();
        }
        self.tick();
    }
}

/// Wynik zapisu dla wtyczki Stream Decka.
fn count(ok: bool) {
    let s = shell::own_telemetry();
    if ok { &s.done } else { &s.failed }.fetch_add(1, Relaxed);
}

/// Oddaje wynik pracy wątku głównemu wątkowi nagrywarki.
fn post<T>(hwnd: isize, msg: u32, v: T) {
    let p = Box::into_raw(Box::new(v));
    unsafe {
        if PostMessageW(Some(HWND(hwnd as _)), msg, WPARAM(0), LPARAM(p as isize)).is_err() {
            drop(Box::from_raw(p));
        }
    }
}

fn menu(hwnd: HWND) {
    // Menu ma własną pętlę komunikatów, więc nie trzymamy wtedy pożyczonego stanu.
    let Some((status, paused, recording, hotkey, screen, start, stop)) =
        with(|a| (a.status().1, a.paused, a.engine.is_some(), a.cfg.skrot.clone(), a.rec.is_some(), a.cfg.skrot_start.clone(), a.cfg.skrot_stop.clone()))
    else {
        return;
    };
    let cmd = unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let add = |id: usize, text: &str, flags: MENU_ITEM_FLAGS| {
            let t = wide(text);
            let _ = AppendMenuW(m, MF_STRING | flags, id, PCWSTR(t.as_ptr()));
        };
        let line = || {
            let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        };
        let check = |b| if b { MF_CHECKED } else { MF_UNCHECKED };
        add(0, &status, MF_GRAYED);
        line();
        add(M_WINDOW, t("Open OutSave"), MF_ENABLED);
        add(M_SAVE, &format!("{}\t{hotkey}", t("Save clip")), if recording { MF_ENABLED } else { MF_GRAYED });
        add(M_RECORD, &if screen { format!("{}\t{stop}", t("Stop screen recording")) } else { format!("{}\t{start}", t("Record screen")) }, MF_ENABLED);
        add(M_PAUSE, t("Pause recording"), check(paused));
        add(M_FOLDER, t("Open clip folder"), MF_ENABLED);
        line();
        add(M_QUIT, t("Quit"), MF_ENABLED);
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let _ = SetForegroundWindow(hwnd);
        let c = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, p.x, p.y, None, hwnd, None);
        let _ = DestroyMenu(m);
        c.0 as usize
    };
    match cmd {
        M_SAVE => drop(with(App::save)),
        M_PAUSE => drop(with(|a| a.command(Command::Pause as usize))),
        M_RECORD => drop(with(|a| a.command(if screen { Command::RecordStop } else { Command::RecordStart } as usize))),
        M_FOLDER => {
            if let Some(f) = with(|a| clips_folder(&a.cfg)) {
                let _ = std::fs::create_dir_all(&f);
                shell::open(&f);
            }
        }
        M_WINDOW => shell::show_window(),
        M_QUIT => unsafe {
            let _ = DestroyWindow(hwnd);
        },
        _ => {}
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            if let Some(k) = Key::ALL.get(wp.0.wrapping_sub(1)) {
                with(|a| a.key(*k));
            }
        }
        WM_CLEANED => {
            let c = *Box::from_raw(lp.0 as *mut Cleaned);
            with(|a| a.cleaned(c));
        }
        WM_TIMER => drop(with(App::tick)),
        shell::WM_COMMAND_UI if wp.0 == Command::Quit as usize => {
            let _ = DestroyWindow(hwnd);
        }
        shell::WM_COMMAND_UI => drop(with(|a| a.command(wp.0))),
        WM_SAVED => {
            let s = *Box::from_raw(lp.0 as *mut Saved);
            with(|a| a.saved(s));
        }
        WM_UPDATE => {
            let r = *Box::from_raw(lp.0 as *mut Result<Option<Release>, String>);
            with(|a| a.update_checked(r));
        }
        WM_FIVEM => {
            let Asked(a, tx) = *Box::from_raw(lp.0 as *mut Asked);
            if let Some(r) = with(|x| x.ask(a)) {
                let _ = tx.send(r);
            }
        }
        WM_TRAY => match lp.0 as u32 {
            WM_LBUTTONUP => shell::show_window(),
            WM_RBUTTONUP => menu(hwnd),
            BALLOON_CLICK => {
                if let Some(Some(p)) = with(|a| a.last_clip.clone()) {
                    shell::reveal(&p);
                }
            }
            _ => {}
        },
        WM_DESTROY => {
            with(|a| {
                if a.rec.is_some() {
                    // Dajemy wątkowi zapisu chwilę na zamknięcie pliku, zanim skończy się proces.
                    let files = clips_folder(&a.cfg).join(store::SCREENS);
                    a.stop_recording();
                    a.stop();
                    for _ in 0..100 {
                        let open = std::fs::read_dir(&files).into_iter().flatten().flatten().any(|f| f.path().extension().is_some_and(|e| e == "tmp"));
                        if !open {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                }
                a.overlay = None;
                a.stop();
                a.notify(NIM_DELETE, None);
            });
            PostQuitMessage(0);
        }
        _ => {
            if with(|a| (msg == a.taskbar_created).then(|| a.notify(NIM_ADD, None))).flatten().is_none() {
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
        }
    }
    LRESULT(0)
}

/// Nagrywarka w tle. Zwraca `false`, gdy już działa inna kopia.
pub fn run(open_window: bool) -> Result<bool> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        shell::replace_other_copy();
        let _one = CreateMutexW(None, true, w!("Local\\Reclip.jedna.kopia"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return Ok(false);
        }
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        log(&format!("start OutSave {}", env!("CARGO_PKG_VERSION")));
        shell::adopt_klipo();
        let (cfg, bad) = match Config::load(&config_path()) {
            Ok(c) => (c, None),
            Err(e) => (Config::default(), Some(format!("{e:#}"))),
        };
        i18n::set(&cfg.jezyk);
        let inst = GetModuleHandleW(None)?;
        let class = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: inst.into(), lpszClassName: shell::RECORDER_CLASS, ..Default::default() };
        RegisterClassW(&class);
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), shell::RECORDER_CLASS, w!("C|"), WS_OVERLAPPED, 0, 0, 0, 0, None, None, Some(inst.into()), None)?;
        let mut app = App {
            hwnd,
            live: cfg.clone(),
            cfg,
            engine: None,
            game: None,
            paused: false,
            retry_at: 0,
            shown_error: String::new(),
            icons: [tray_icon(false), tray_icon(true)],
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            last_clip: None,
            saving: 0,
            hotkey_off_until: 0,
            title: String::new(),
            controls: Default::default(),
            rec: None,
            restart_later: false,
            keys_on: vec![],
            keys_busy: vec![],
            overlay: None,
            overlay_on: true,
            presents: (0, 0),
            fps: 0,
            clean_at: now() + 20 * TICKS_PER_SEC,
            cleaning: false,
            low_disk: false,
            presence: Default::default(),
            session: Default::default(),
            update_at: now() + 30 * TICKS_PER_SEC,
            checking: false,
            update: None,
            server: None,
            asked: Default::default(),
            links: (false, false),
            cs2_key: Default::default(),
            rounds: Default::default(),
        };
        app.notify(NIM_ADD, None);
        app.settle();
        let background = app.cfg.start_w_tle;
        match bad {
            Some(e) => app.balloon(t("Settings have an error"), &tf("{0}. Using defaults.", &[format!("{e}")]), true),
            None => app.tick(),
        }
        if super::update::finished() {
            app.balloon(t("OutSave was updated"), &tf("Version {0} is running.", &[env!("CARGO_PKG_VERSION").into()]), false);
        }
        app.publish();
        APP.with(|a| *a.borrow_mut() = Some(app));
        if shell::autostart() {
            shell::set_autostart(true, background); // program mógł zostać przeniesiony do innego folderu
        }
        if open_window {
            shell::show_window();
        }
        SetTimer(Some(hwnd), 1, 1000, None);
        // Wtyczka Stream Decka uruchamia stąd OutSave, gdy jest zamknięty.
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::fs::write(super::cache_dir("program.txt"), exe.to_string_lossy().as_bytes());
        }
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        log("exit");
        Ok(true)
    }
}

/// Osiem sekund nagrania głównego monitora i raport zrozumiały bez zaglądania w kod.
pub fn self_test(quiet: bool) -> Result<bool> {
    use std::sync::atomic::Ordering::Relaxed;
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let cfg = Config::load(&config_path())?;
    i18n::set(&cfg.jezyk);
    let start = local_time();
    log(&format!("recording test {:02}:{:02}", start.wHour, start.wMinute));
    let e = Engine::start(&cfg, Target::Index(cfg.monitor), &Default::default())?;
    let cpu = super::cpu_time();
    let t0 = now();
    while now() - t0 < 8 * TICKS_PER_SEC && e.error().is_none() {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let cpu = (super::cpu_time() - cpu) as f64 / (now() - t0) as f64 * 100.0;
    let s = e.stats;
    let mut text = format!("{}\nFrames: {} / encoded: {} / dropped: {} / late: {}\nCPU: {cpu:.1}% of one core, buffer: {:.1} MB\n", e.info.lock().unwrap(), s.frames.load(Relaxed), s.encoded.load(Relaxed), s.dropped.load(Relaxed), s.late.load(Relaxed), e.ring.lock().unwrap().bytes().0 as f64 / 1e6);
    let r = match (e.error(), e.snapshot()) {
        (Some(err), _) => Err(err),
        (None, None) => Err("no frame was produced".into()),
        (None, Some(c)) => {
            let audio: Vec<_> = c.audio.iter().zip(&e.names).map(|(a, n)| format!("{n}: {}", a.len())).collect();
            text += &format!("Audio packets: {}\n", audio.join(", "));
            let p = engine::clip_path(&clips_folder(&cfg), "Test", cfg.grupuj, "");
            crate::edit::save(&c, &e.names, &p).map(|_| p).map_err(|e| format!("{e:#}"))
        }
    };
    drop(e);
    let ok = r.is_ok();
    text += &match &r {
        Ok(p) => format!("\n{}\n{}", t("IT WORKS. Watch the clip:"), p.display()),
        Err(e) => format!("\n{}\n\n{}", tf("NOT WORKING: {0}", &[e.to_string()]), tf("Details: {0}", &[log_path().display().to_string()])),
    };
    log(&format!("test result:\n{text}"));
    if !quiet {
        message(&text, if ok { MB_ICONINFORMATION } else { MB_ICONWARNING });
        if let Ok(p) = r {
            shell::reveal(&p);
        }
    }
    Ok(ok)
}
