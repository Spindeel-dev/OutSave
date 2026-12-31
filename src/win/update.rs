//! Pobranie nowego wydania przez WinHTTP (szyfrowanie i certyfikaty sprawdza Windows) i uruchomienie instalatora.
use super::{cache_dir, log, shell::own_telemetry, store_app, wide};
use crate::update::{self, genuine, Release, Version};
use anyhow::{bail, ensure, Context, Result};
use std::{ffi::c_void, path::PathBuf, sync::atomic::Ordering::Relaxed};
use windows::{core::{w, PCWSTR}, Win32::Networking::WinHttp::*};

/// Kopia z instalatora ma obok siebie program do odinstalowania; tylko taką umiemy podmienić.
pub fn installed() -> bool {
    !store_app::packaged() && std::env::current_exe().is_ok_and(|e| e.with_file_name("unins000.exe").exists())
}

fn folder() -> PathBuf {
    cache_dir("update")
}
fn file(v: Version) -> PathBuf {
    folder().join(format!("ReClip-Setup-{v}.exe"))
}
/// Wersja, którą już próbowaliśmy zainstalować.
fn note() -> PathBuf {
    folder().join("tried.txt")
}
pub fn tried() -> Option<Version> {
    std::fs::read_to_string(note()).ok().and_then(|s| Version::parse(&s))
}

/// Po starcie: sprząta i mówi, czy właśnie się zaktualizowaliśmy.
pub fn finished() -> bool {
    let current = Version::current();
    let done = tried() == Some(current);
    for f in std::fs::read_dir(folder()).into_iter().flatten().flatten() {
        let name = f.file_name().to_string_lossy().to_string();
        let old = name.strip_prefix("ReClip-Setup-").and_then(|n| Version::parse(n.trim_end_matches(".exe"))).is_some_and(|v| v <= current);
        if old || done && name == "tried.txt" {
            let _ = std::fs::remove_file(f.path());
        }
    }
    done
}

struct Handle(*mut c_void);
impl Handle {
    fn new(h: *mut c_void) -> Result<Handle> {
        if h.is_null() {
            return Err(windows::core::Error::from_thread().into());
        }
        Ok(Handle(h))
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

fn get(url: &str) -> Result<Vec<u8>> {
    let (scheme, rest) = url.split_once("://").context("address")?;
    let (host, path) = rest.split_once('/').context("address")?;
    let secure = scheme == "https";
    ensure!(secure || update::FEED.starts_with("http://"), "not encrypted");
    let (host, port) = match host.split_once(':') {
        Some((h, p)) => (h, p.parse()?),
        None => (host, if secure { 443 } else { 80 }),
    };
    let (agent, host, path) = (wide(&format!("ReClip/{}", env!("CARGO_PKG_VERSION"))), wide(host), wide(&format!("/{path}")));
    unsafe {
        let s = Handle::new(WinHttpOpen(PCWSTR(agent.as_ptr()), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None, None, 0))?;
        WinHttpSetTimeouts(s.0, 15_000, 15_000, 30_000, 30_000)?;
        let c = Handle::new(WinHttpConnect(s.0, PCWSTR(host.as_ptr()), port, 0))?;
        let flags = if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        // Przekierowania z https na http WinHTTP domyślnie odrzuca.
        let r = Handle::new(WinHttpOpenRequest(c.0, w!("GET"), PCWSTR(path.as_ptr()), None, None, std::ptr::null(), flags))?;
        WinHttpSendRequest(r.0, None, None, 0, 0, 0)?;
        WinHttpReceiveResponse(r.0, std::ptr::null_mut())?;
        let (mut status, mut n) = (0u32, 4u32);
        WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, None, Some(&mut status as *mut _ as _), &mut n, std::ptr::null_mut())?;
        ensure!(status == 200, "server answered {status}");
        let mut out = Vec::new();
        let mut b = vec![0u8; 1 << 16];
        loop {
            let mut n = 0;
            WinHttpReadData(r.0, b.as_mut_ptr() as _, b.len() as u32, &mut n)?;
            if n == 0 {
                return Ok(out);
            }
            out.extend_from_slice(&b[..n as usize]);
            ensure!(out.len() as u64 <= update::MAX_SIZE, "file too big");
        }
    }
}

/// Zwraca nowsze wydanie, jeśli jest. Dla kopii z instalatora także pobiera je i sprawdza.
pub fn check() -> Result<Option<Release>> {
    let state = |s: u32| own_telemetry().update.store(s, Relaxed);
    state(update::CHECKING);
    let r = update::parse(&get(update::FEED)?)?;
    if r.version <= Version::current() {
        return Ok(None);
    }
    own_telemetry().update_version.store(r.version.pack(), Relaxed);
    if !installed() {
        return Ok(Some(r));
    }
    let to = file(r.version);
    if std::fs::read(&to).is_ok_and(|b| genuine(&b, &r)) {
        return Ok(Some(r));
    }
    state(update::DOWNLOADING);
    log(&format!("update: downloading {}", r.version));
    let data = get(&r.url)?;
    if !genuine(&data, &r) {
        bail!("the downloaded file has the wrong checksum");
    }
    std::fs::create_dir_all(folder())?;
    std::fs::write(&to, data)?;
    Ok(Some(r))
}

/// Instalator zamyka ReClip, podmienia pliki i uruchamia go znowu, z oknem albo w tle.
pub fn install(r: &Release, window: bool) -> Result<()> {
    let p = file(r.version);
    ensure!(genuine(&std::fs::read(&p)?, r), "the downloaded file has changed");
    // Zapisane przed próbą: nieudana aktualizacja nie może powtarzać się w kółko.
    std::fs::write(note(), r.version.to_string())?;
    log(&format!("update: installing {}", r.version));
    std::process::Command::new(&p)
        .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", if window { "/UPDATE=window" } else { "/UPDATE=tray" }])
        .spawn()?;
    Ok(())
}
