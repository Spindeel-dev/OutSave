//! Wersja z Microsoft Store (MSIX). Windows trzyma tam rejestr i AppData programu osobno,
//! więc wpis w kluczu Run nie działa, a inne programy nie widzą pliku dziennika pod zwykłą ścieżką.
//! W zwykłym outsave.exe `packaged()` zwraca `false` i nic z tego pliku nie jest używane.
use super::{config_path, log, log_path};
use crate::config::Config;
use std::{path::PathBuf, sync::OnceLock};
use windows::{
    core::{h, Result},
    ApplicationModel::{Activation::ActivationKind, AppInstance, StartupTask, StartupTaskState},
    Storage::ApplicationData,
    Win32::{Foundation::APPMODEL_ERROR_NO_PACKAGE, Storage::Packaging::Appx::GetCurrentPackageFullName},
};

pub fn packaged() -> bool {
    static P: OnceLock<bool> = OnceLock::new();
    *P.get_or_init(|| {
        let mut n = 0;
        unsafe { GetCurrentPackageFullName(&mut n, None) != APPMODEL_ERROR_NO_PACKAGE }
    })
}

/// WinRT na osobnym wątku: czekanie na wynik w wątku okna mogłoby je zablokować.
fn winrt<T: Send + 'static>(what: &str, f: impl FnOnce() -> Result<T> + Send + 'static) -> Option<T> {
    match std::thread::spawn(f).join() {
        Ok(Ok(v)) => Some(v),
        Ok(Err(e)) => {
            log(&format!("{what}: {e}"));
            None
        }
        Err(_) => None,
    }
}

/// Ta sama nazwa jest w packaging/msix/AppxManifest.xml.
fn task() -> Result<StartupTask> {
    StartupTask::GetAsync(h!("OutSaveStartup"))?.join()
}
fn is_on(s: StartupTaskState) -> bool {
    s == StartupTaskState::Enabled || s == StartupTaskState::EnabledByPolicy
}

pub fn autostart() -> bool {
    winrt("autostart", || task()?.State()).is_some_and(is_on)
}

/// Gdy użytkownik wyłączył program w Menedżerze zadań, Windows nie pozwoli go włączyć stąd.
pub fn set_autostart(on: bool) {
    let r = winrt("autostart", move || {
        let t = task()?;
        if is_on(t.State()?) == on {
            return t.State();
        }
        if on {
            t.RequestEnableAsync()?.join()
        } else {
            t.Disable()?;
            t.State()
        }
    });
    if let Some(s) = r.filter(|s| is_on(*s) != on) {
        log(&format!("autostart: Windows kept state {}", s.0));
    }
}

/// Start razem z Windows, gdy w ustawieniach wybrano start w tle.
pub fn quiet_login() -> bool {
    packaged()
        && winrt("activation", || AppInstance::GetActivatedEventArgs()?.Kind()).is_some_and(|k| k == ActivationKind::StartupTask)
        && Config::load(&config_path()).unwrap_or_default().start_w_tle
}

/// Miejsce dziennika widoczne dla innych programów, np. Notatnika.
pub fn real_log_path() -> PathBuf {
    let usual = log_path();
    if !packaged() {
        return usual;
    }
    winrt("log path", || ApplicationData::Current()?.LocalCacheFolder()?.Path())
        .map(|p| PathBuf::from(p.to_string()).join("Local").join("OutSave").join("outsave.log"))
        .filter(|p| p.exists())
        .unwrap_or(usual)
}
