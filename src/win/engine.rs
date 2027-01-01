//! Wątki nagrywania i zapis klipu.
use super::{audio::{self, Controls}, capture::{Capture, Target}, encoder::Encoder, log, now, Event};
use crate::{config::Config, edit::free_name, ring::{Clip, Packet, Ring}, spool::Spooler, telemetry::Telemetry, SLEEP_GAP, TICKS_PER_SEC};
use anyhow::{bail, Context, Result};
use std::{
    path::{Path, PathBuf},
    sync::{atomic::Ordering::Relaxed, Arc, Mutex},
    thread::JoinHandle,
};
use windows::Win32::{
    Foundation::{CloseHandle, WAIT_OBJECT_0},
    Media::MediaFoundation::{MFShutdown, MFStartup, MFSTARTUP_LITE, MF_VERSION},
    System::{
        Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED},
        Threading::*,
    },
};

pub struct Engine {
    pub ring: Arc<Mutex<Ring>>,
    pub stats: &'static Telemetry,
    pub info: Arc<Mutex<String>>,
    pub names: Vec<&'static str>,
    shot: Arc<Mutex<Option<PathBuf>>>,
    error: Arc<Mutex<Option<String>>>,
    stop: Arc<Event>,
    threads: Vec<JoinHandle<()>>,
}

fn spawn(
    name: &'static str,
    priority: THREAD_PRIORITY,
    error: Arc<Mutex<Option<String>>>,
    body: impl FnOnce() -> Result<()> + Send + 'static,
) -> Result<JoinHandle<()>> {
    Ok(std::thread::Builder::new().name(name.into()).spawn(move || unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let _ = SetThreadPriority(GetCurrentThread(), priority);
        let r = MFStartup(MF_VERSION, MFSTARTUP_LITE).context("Media Foundation (Windows N needs the Media Feature Pack)");
        let mf = r.is_ok();
        if let Err(e) = r.and_then(|_| body()) {
            let e = format!("{name}: {e:#}");
            log(&format!("ERROR {e}"));
            error.lock().unwrap().get_or_insert(e);
        }
        if mf {
            let _ = MFShutdown();
        }
        if com {
            CoUninitialize();
        }
    })?)
}

impl Engine {
    pub fn start(cfg: &Config, target: Target, controls: &Arc<Controls>) -> Result<Engine> {
        let names = cfg.tracks();
        let ring = Arc::new(Mutex::new(Ring::new(cfg.sekundy, names.len())));
        let stop = Arc::new(Event::new(true)?);
        let error = Arc::new(Mutex::new(None));
        let stats = super::shell::own_telemetry();
        stats.reset();
        let mut e = Engine { ring, stats, info: Default::default(), names, shot: Default::default(), error, stop, threads: vec![] };
        let (c, r, s, st, sh) = (cfg.clone(), e.ring.clone(), e.stop.clone(), e.info.clone(), e.shot.clone());
        e.threads.push(spawn("video", THREAD_PRIORITY_HIGHEST, e.error.clone(), move || video(&c, target, &r, &s, stats, &st, &sh))?);
        let (c, r, s, k) = (cfg.clone(), e.ring.clone(), e.stop.clone(), controls.clone());
        // Awaria dźwięku nie zatrzymuje obrazu: jest w dzienniku, klip powstaje bez tej ścieżki.
        e.threads.push(spawn("audio", THREAD_PRIORITY_ABOVE_NORMAL, Default::default(), move || audio::run(&c, &r, &s, stats, &k))?);
        let (r, s) = (e.ring.clone(), e.stop.clone());
        e.threads.push(spawn("buffer", THREAD_PRIORITY_NORMAL, Default::default(), move || {
            spool(&r, &s, stats);
            Ok(())
        })?);
        Ok(e)
    }

    pub fn error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }

    /// Zapisuje zrzut ekranu do pliku PNG przy najbliższej klatce.
    pub fn screenshot(&self, to: PathBuf) {
        *self.shot.lock().unwrap() = Some(to);
    }

    pub fn snapshot(&self) -> Option<Clip> {
        self.ring.lock().unwrap().snapshot()
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop.set();
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
        let s = &self.stats;
        log(&format!(
            "stop: frames {}, encoded {}, dropped by encoder {}, late {}",
            s.frames.load(Relaxed), s.encoded.load(Relaxed), s.dropped.load(Relaxed), s.late.load(Relaxed)
        ));
    }
}

/// Co sekundę odkłada starszą część długiego bufora na dysk.
fn spool(ring: &Mutex<Ring>, stop: &Event, stats: &Telemetry) {
    let dir = super::log_path().with_file_name("buffer");
    let mut s = Spooler::new(dir.clone());
    let mut since_check = 0;
    let (mut at, mut cpu) = (now(), super::cpu_time());
    while !stop.wait(1000) {
        let (t, c) = (now(), super::cpu_time());
        stats.cpu.store(((c - cpu) * 1000 / (t - at).max(1)) as u32, Relaxed);
        (at, cpu) = (t, c);
        {
            let r = ring.lock().unwrap();
            let (ram, disk) = r.bytes();
            stats.ram.store(ram as u64, Relaxed);
            stats.disk.store(disk as u64, Relaxed);
            stats.buffer_ms.store((r.seconds() * 1000.0) as u32, Relaxed);
        }
        if since_check == 0 && ring.lock().unwrap().wants_disk() {
            let _ = std::fs::create_dir_all(&dir);
            // Nigdy nie zapychamy dysku systemowego do końca.
            if super::shell::free_space(&dir).is_some_and(|n| n < 2_000_000_000) {
                log("low disk space: buffer shortened to 2 min");
                ring.lock().unwrap().ram_only();
            }
        }
        since_check = (since_check + 1) % 20;
        if let Err(e) = s.step(ring) {
            log(&format!("ERROR disk buffer: {e}; buffer shortened to 2 min"));
            ring.lock().unwrap().ram_only();
        }
    }
}

struct Timer(windows::Win32::Foundation::HANDLE);
impl Drop for Timer {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn video(cfg: &Config, target: Target, ring: &Mutex<Ring>, stop: &Event, stats: &Telemetry, about: &Mutex<String>, shot: &Mutex<Option<PathBuf>>) -> Result<()> {
    let mut cap = Capture::new(target, cfg.max_wysokosc, cfg.fps, cfg.kursor)?;
    let (w, h) = cap.out;
    let bitrate = cfg.bitrate(w, h);
    let mut enc = Encoder::new(&cap.device, cap.luid, (w, h), cfg.fps, bitrate, cfg.kodek, &cfg.koder)?;
    let info = format!(
        "graphics card: {}; encoder: {} ({}); {w}x{h} {} FPS, {:.0} Mbps",
        cap.adapter, enc.name, if enc.hardware { "hardware" } else { "SOFTWARE, uses the CPU" }, cfg.fps,
        bitrate as f64 / 1e6
    );
    log(&info);
    *about.lock().unwrap() = info;
    stats.width.store(w, Relaxed);
    stats.height.store(h, Relaxed);
    stats.hardware.store(enc.hardware as u32, Relaxed);
    stats.set_gpu(&cap.adapter);
    {
        let mut r = ring.lock().unwrap();
        (r.width, r.height) = (w, h);
    }

    let timer = unsafe {
        // Dokładny zegar bez podnoszenia częstotliwości zegara całego systemu (Windows 10 1803+).
        let hi = CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0);
        Timer(hi.or_else(|_| CreateWaitableTimerExW(None, None, 0, TIMER_ALL_ACCESS.0))?)
    };
    let waits = [stop.raw(), enc.wake.raw(), timer.0];
    let t0 = now();
    let at = |n: i64| t0 + n * TICKS_PER_SEC / cfg.fps as i64;
    let mut n = 0i64;
    let mut out = Vec::new();
    let mut last_output = t0;
    let mut started = t0;
    let mut waiting_since: Option<i64> = None;
    let mut shot_to = None;

    loop {
        let left = at(n) - now();
        if left > 0 {
            unsafe {
                SetWaitableTimer(timer.0, &-left, 0, None, None, false)?;
                let r = WaitForMultipleObjects(&waits, false, 1000);
                if r == WAIT_OBJECT_0 {
                    return Ok(());
                }
            }
        } else if stop.wait(0) {
            return Ok(());
        }
        enc.pump(&mut out)?;

        let t = now();
        if t - at(n) > SLEEP_GAP {
            log("gap (sleep?), restarting the buffer");
            out.clear();
            ring.lock().unwrap().clear();
            last_output = t;
            started = t;
            n = (t - t0) / TICKS_PER_SEC * cfg.fps as i64;
        }
        if waiting_since.is_none() && t - started > 10 * TICKS_PER_SEC {
            bail!("Windows returned no screen image for 10 s");
        }
        if t >= at(n) {
            // Jeśli system nas przytrzymał, przeskakujemy zaległe klatki zamiast je gonić.
            while at(n + 1) <= t {
                n += 1;
                stats.late.fetch_add(1, Relaxed);
            }
            if let Some(p) = shot.lock().unwrap().take() {
                shot_to = Some(p);
                cap.request_shot(t);
            }
            let frame = cap.grab(t)?;
            stats.presents.store(cap.presents, Relaxed);
            if let (Some(s), true) = (cap.shot_done.take(), shot_to.is_some()) {
                let to = shot_to.take().unwrap();
                std::thread::spawn(move || {
                    let rgb: Vec<u8> = s.bgra.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
                    if let Err(e) = crate::ui::write_png(s.w, s.h, false, &rgb, &to) {
                        log(&format!("screenshot: {e}"));
                    }
                });
            }
            if let Some(buf) = frame {
                stats.frames.fetch_add(1, Relaxed);
                waiting_since.get_or_insert(t);
                if !enc.submit(&buf, at(n) - t0, &mut out)? {
                    stats.dropped.fetch_add(1, Relaxed);
                }
            }
            n += 1;
        }

        if !out.is_empty() {
            last_output = t;
            stats.encoded.fetch_add(out.len() as u64, Relaxed);
            stats.video_bytes.fetch_add(out.iter().map(|e| e.unit.data.len() as u64).sum(), Relaxed);
            let mut r = ring.lock().unwrap();
            r.set_params(&enc.params);
            for e in out.drain(..) {
                r.push_video(Packet { pts: t0 + e.pts, key: e.unit.key, data: e.unit.data.into() });
            }
        } else if waiting_since.is_some_and(|s| t - s.max(last_output) > 5 * TICKS_PER_SEC) {
            bail!("encoder {} returned no video for 5 s", enc.name);
        }
    }
}

/// Bez podziału na gry nazwa gry i tak zostaje na początku nazwy pliku.
/// Dopisek po dacie biblioteka pokazuje jako tytuł.
pub fn clip_path(folder: &Path, game: &str, group: bool, note: &str) -> PathBuf {
    free_name(&if group { folder.join(game) } else { folder.to_path_buf() }, format!("{} {note}", stamped(game)).trim_end())
}
pub fn stamped(name: &str) -> String {
    let t = super::local_time();
    format!("{name} {:04}-{:02}-{:02} {:02}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}
