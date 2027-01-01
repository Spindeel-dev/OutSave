pub mod aac;
pub mod app;
pub mod audio;
pub mod capture;
pub mod discord;
pub mod encoder;
pub mod engine;
pub mod hdr;
pub mod http;
pub mod movie;
pub mod overlay;
pub mod player;
pub mod shell;
pub mod sound;
pub mod store_app;
pub mod transcode;
pub mod update;

use std::{io::Write, path::PathBuf, sync::{Mutex, OnceLock}};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{CloseHandle, FILETIME, HANDLE, SYSTEMTIME, WAIT_OBJECT_0},
        System::{
            Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
            SystemInformation::GetLocalTime,
            Threading::{CreateEventW, GetCurrentProcess, GetProcessTimes, SetEvent, WaitForSingleObject},
        },
    },
};

/// Zegar QPC w jednostkach 100 ns, wspólny dla obrazu i dźwięku.
pub fn now() -> i64 {
    static FREQ: OnceLock<i64> = OnceLock::new();
    let mut c = 0;
    // Od Windows XP te wywołania nie zawodzą.
    unsafe {
        let f = *FREQ.get_or_init(|| {
            let mut f = 0;
            let _ = QueryPerformanceFrequency(&mut f);
            f.max(1)
        });
        let _ = QueryPerformanceCounter(&mut c);
        (c as i128 * crate::TICKS_PER_SEC as i128 / f as i128) as i64
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Zdarzenie systemowe zamykane razem z ostatnim właścicielem.
pub struct Event(HANDLE);
unsafe impl Send for Event {}
unsafe impl Sync for Event {}
impl Event {
    pub fn new(manual: bool) -> windows::core::Result<Event> {
        unsafe { CreateEventW(None, manual, false, PCWSTR::null()).map(Event) }
    }
    pub fn set(&self) {
        unsafe {
            let _ = SetEvent(self.0);
        }
    }
    pub fn wait(&self, ms: u32) -> bool {
        unsafe { WaitForSingleObject(self.0, ms) == WAIT_OBJECT_0 }
    }
    pub fn raw(&self) -> HANDLE {
        self.0
    }
}
impl Drop for Event {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub fn local_time() -> SYSTEMTIME {
    unsafe { GetLocalTime() }
}

/// Kto używał programu pod nazwą ReClip, zostaje przy swoich folderach.
pub fn named(base: PathBuf) -> PathBuf {
    let old = base.join("Reclip");
    if old.is_dir() { old } else { base.join("OutSave") }
}
/// Plik naszego programu, także sprzed zmiany nazwy.
pub fn ours(exe: &str) -> bool {
    let e = exe.to_lowercase();
    e.starts_with("outsave") || e.starts_with("reclip")
}
fn env_dir(var: &str) -> PathBuf {
    named(std::env::var_os(var).map(PathBuf::from).unwrap_or_else(std::env::temp_dir))
}
pub fn config_path() -> PathBuf {
    env_dir("APPDATA").join("config.toml")
}
pub fn log_path() -> PathBuf {
    env_dir("LOCALAPPDATA").join("outsave.log")
}

pub fn cache_dir(name: &str) -> PathBuf {
    env_dir("LOCALAPPDATA").join(name)
}

static LOG: Mutex<Option<std::fs::File>> = Mutex::new(None);

pub fn log_init() {
    let p = log_path();
    let _ = std::fs::create_dir_all(p.parent().unwrap());
    if std::fs::metadata(&p).is_ok_and(|m| m.len() > 1_000_000) {
        let _ = std::fs::remove_file(&p);
    }
    *LOG.lock().unwrap() = std::fs::OpenOptions::new().create(true).append(true).open(p).ok();
    std::panic::set_hook(Box::new(|i| log(&format!("CRASH: {i}"))));
}

pub fn log(s: &str) {
    if let Ok(mut g) = LOG.lock() {
        if let Some(f) = g.as_mut() {
            let t = local_time();
            let _ = writeln!(
                f,
                "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} {s}",
                t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
            );
        }
    }
}

/// Czas procesora zużyty przez ten proces (100 ns).
pub fn cpu_time() -> i64 {
    let mut t = [FILETIME::default(); 4];
    let [a, b, k, u] = &mut t;
    unsafe {
        let _ = GetProcessTimes(GetCurrentProcess(), a, b, k, u);
    }
    let v = |f: FILETIME| (f.dwHighDateTime as i64) << 32 | f.dwLowDateTime as i64;
    v(t[2]) + v(t[3])
}
