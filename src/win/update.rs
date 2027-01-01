//! Pobranie nowego wydania i uruchomienie instalatora.
use super::{cache_dir, http, log, shell::own_telemetry, store_app};
use crate::update::{self, genuine, Release, Version};
use anyhow::{bail, ensure, Result};
use std::{path::PathBuf, sync::atomic::Ordering::Relaxed};

/// Kopia z instalatora ma obok siebie program do odinstalowania; tylko taką umiemy podmienić.
pub fn installed() -> bool {
    !store_app::packaged() && std::env::current_exe().is_ok_and(|e| e.with_file_name("unins000.exe").exists())
}

fn folder() -> PathBuf {
    cache_dir("update")
}
fn file(v: Version) -> PathBuf {
    folder().join(format!("OutSave-Setup-{v}.exe"))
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
        let old = name.strip_prefix("OutSave-Setup-").or_else(|| name.strip_prefix("ReClip-Setup-")).and_then(|n| Version::parse(n.trim_end_matches(".exe"))).is_some_and(|v| v <= current);
        if old || done && name == "tried.txt" {
            let _ = std::fs::remove_file(f.path());
        }
    }
    done
}

fn get(url: &str) -> Result<Vec<u8>> {
    ensure!(url.starts_with("https://") || update::FEED.starts_with("http://"), "not encrypted");
    let a = http::request("GET", url, None, update::MAX_SIZE)?;
    ensure!(a.status == 200, "server answered {}", a.status);
    Ok(a.body)
}

/// Zwraca nowsze wydanie, jeśli jest. Dla kopii z instalatora także pobiera je i sprawdza.
pub fn check() -> Result<Option<Release>> {
    let state = |s: u32| own_telemetry().update.store(s, Relaxed);
    state(update::CHECKING);
    let r = update::parse(&get(update::FEED).or_else(|_| get(update::OLD_FEED))?)?;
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

/// Instalator zamyka OutSave, podmienia pliki i uruchamia go znowu, z oknem albo w tle.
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
