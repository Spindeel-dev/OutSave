//! outsave-streamdeck.exe: uruchamia ją program Stream Deck. Steruje działającą nagrywarką.
#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    if let (Some(port), Some(uuid), Some(event)) = (arg("-port").and_then(|p| p.parse().ok()), arg("-pluginUUID"), arg("-registerEvent")) {
        let _ = plugin::run(port, &uuid, &event);
    }
}

#[cfg(windows)]
mod plugin {
    use outsave::{deck::*, ui::State, win::{cache_dir, shell}};
    use std::{collections::HashMap, path::PathBuf, sync::{atomic::Ordering::Relaxed, mpsc::{self, RecvTimeoutError}}, time::{Duration, Instant}};

    /// Zapis długiego klipu trwa; po tym czasie już nie czekamy na wynik.
    const PATIENCE: Duration = Duration::from_secs(120);

    struct Button {
        action: Action,
        shown: Option<(u32, Option<String>)>,
        /// Liczniki sprzed naciśnięcia i jego czas.
        waiting: Option<(u32, u32, Instant)>,
    }

    fn now() -> Now {
        let state = shell::state().0;
        let t = shell::telemetry().filter(|_| state != State::Off);
        let v = |f: fn(&outsave::telemetry::Telemetry) -> u32| t.map_or(0, f);
        Now {
            state,
            rec: v(|t| t.rec.load(Relaxed)),
            rec_seconds: v(|t| t.rec_seconds.load(Relaxed)),
            mic_muted: v(|t| t.mic_muted.load(Relaxed)) != 0,
            sound_muted: v(|t| t.sound_muted.load(Relaxed)) != 0,
            done: v(|t| t.done.load(Relaxed)),
            failed: v(|t| t.failed.load(Relaxed)),
        }
    }

    /// Nagrywarka zapisuje przy starcie, gdzie jest jej plik.
    fn program() -> Option<PathBuf> {
        let p = PathBuf::from(std::fs::read_to_string(cache_dir("program.txt")).ok()?.trim());
        (p.file_name()?.eq_ignore_ascii_case("outsave.exe") && p.is_absolute() && p.exists()).then_some(p)
    }

    pub fn run(port: u16, uuid: &str, event: &str) -> anyhow::Result<()> {
        let mut out = Socket::connect(port)?;
        out.send(&serde_json::json!({"event": event, "uuid": uuid}))?;
        let mut input = out.copy()?;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            while let Ok(v) = input.read() {
                if tx.send(v).is_err() {
                    break;
                }
            }
        });
        let mut buttons: HashMap<String, Button> = HashMap::new();
        loop {
            // Bez przycisków na wierzchu nie ma czego odświeżać.
            let wait = Duration::from_millis(if buttons.is_empty() { 60_000 } else { 250 });
            let msg = match rx.recv_timeout(wait) {
                Ok(v) => Some(v),
                Err(RecvTimeoutError::Timeout) => None,
                // Stream Deck został zamknięty.
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            };
            let n = now();
            if let Some(v) = msg {
                let context = v["context"].as_str().unwrap_or("").to_string();
                let action = v["action"].as_str().and_then(Action::parse);
                match (v["event"].as_str().unwrap_or(""), action) {
                    ("willAppear", Some(action)) => drop(buttons.insert(context, Button { action, shown: None, waiting: None })),
                    ("willDisappear", _) => drop(buttons.remove(&context)),
                    ("keyDown", Some(a)) => {
                        let want = v["payload"]["userDesiredState"].as_u64().map(|w| w as u32);
                        match press(a, &n, want) {
                            Do::Send(c) => shell::command(c),
                            Do::Wait(c) => {
                                if let Some(b) = buttons.get_mut(&context) {
                                    b.waiting = Some((n.done, n.failed, Instant::now()));
                                }
                                shell::command(c);
                            }
                            Do::Open if n.state != State::Off => shell::command(outsave::ui::sys::Command::Show),
                            Do::Open => match program() {
                                Some(p) => shell::open(&p),
                                None => out.send(&simple("showAlert", &context))?,
                            },
                            Do::Nothing => {}
                            Do::Alert => out.send(&simple("showAlert", &context))?,
                        }
                    }
                    _ => {}
                }
            }
            for (context, b) in &mut buttons {
                if let Some((done, failed, at)) = b.waiting {
                    let result = if n.failed != failed || n.state == State::Off { Some("showAlert") } else if n.done != done { Some("showOk") } else { None };
                    if let Some(r) = result {
                        out.send(&simple(r, context))?;
                    }
                    if result.is_some() || at.elapsed() > PATIENCE {
                        b.waiting = None;
                    }
                }
                let new = look(b.action, &n);
                if b.shown.as_ref() == Some(&new) {
                    continue;
                }
                if b.shown.as_ref().map(|s| s.0) != Some(new.0) {
                    out.send(&set_state(context, new.0))?;
                }
                if b.shown.as_ref().and_then(|s| s.1.as_ref()) != new.1.as_ref() {
                    out.send(&set_title(context, new.1.as_deref()))?;
                }
                b.shown = Some(new);
            }
        }
    }
}

#[cfg(not(windows))]
fn main() {}
