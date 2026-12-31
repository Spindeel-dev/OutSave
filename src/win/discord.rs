//! Wątek, który utrzymuje status na Discordzie, dopóki działa nagrywarka.
use super::{log, shell::own_telemetry};
use crate::discord::{self, Activity, BAD_ID, CONNECTED, OFF, SEARCHING};
use std::{fs::{File, OpenOptions}, sync::{atomic::Ordering::Relaxed, mpsc::{self, RecvTimeoutError}}, time::Duration};

/// Co tyle próbujemy połączenia i sprawdzamy, czy Discord dalej działa. Discord przyjmuje 5 zmian na 20 s.
const EVERY: Duration = Duration::from_secs(15);

struct Want {
    id: String,
    activity: Option<Activity>,
}

#[derive(Default)]
pub struct Presence {
    tx: Option<mpsc::Sender<Want>>,
    last: Option<Activity>,
    id: String,
}

impl Presence {
    /// `id` pusty = wyłączone. Wątek powstaje dopiero, gdy jest potrzebny.
    pub fn set(&mut self, id: &str, activity: Option<Activity>) {
        if id.is_empty() {
            // Zamknięcie kanału kończy wątek, a z nim połączenie i status.
            if self.tx.take().is_some() {
                *self = Presence::default();
            }
            return;
        }
        if self.tx.is_some() && self.id == id && self.last == activity {
            return;
        }
        let tx = self.tx.get_or_insert_with(|| {
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || work(rx));
            tx
        });
        (self.id, self.last) = (id.into(), activity.clone());
        let _ = tx.send(Want { id: id.into(), activity });
    }
}

fn connect(id: &str) -> Option<File> {
    for n in 0..10 {
        let Ok(mut f) = OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\discord-ipc-{n}")) else { continue };
        match discord::hello(&mut f, id) {
            Ok(true) => {
                log("Discord: connected");
                return Some(f);
            }
            Ok(false) => {
                log("Discord: unknown application ID");
                own_telemetry().discord.store(BAD_ID, Relaxed);
                return None;
            }
            Err(e) => log(&format!("Discord: {e:#}")),
        }
    }
    None
}

fn work(rx: mpsc::Receiver<Want>) {
    let state = &own_telemetry().discord;
    let Ok(mut want) = rx.recv() else { return };
    let (mut pipe, mut n): (Option<File>, u64) = (None, 0);
    state.store(SEARCHING, Relaxed);
    loop {
        if pipe.is_none() && state.load(Relaxed) != BAD_ID {
            state.store(SEARCHING, Relaxed);
            pipe = connect(&want.id);
        }
        if let Some(p) = &mut pipe {
            n += 1;
            // Powtórzenie tego samego nic nie zmienia, a wykrywa zamknięcie Discorda.
            match discord::show(p, want.activity.as_ref(), n) {
                Ok(()) => state.store(CONNECTED, Relaxed),
                Err(e) => {
                    log(&format!("Discord: {e:#}"));
                    pipe = None;
                    state.store(SEARCHING, Relaxed);
                }
            }
        }
        let mut next = match rx.recv_timeout(EVERY) {
            Ok(w) => w,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        // Szybkie zmiany łączymy w jedną, żeby zmieścić się w limicie.
        std::thread::sleep(Duration::from_millis(if pipe.is_some() { 4000 } else { 0 }));
        while let Ok(w) = rx.try_recv() {
            next = w;
        }
        if next.id != want.id {
            pipe = None;
            state.store(SEARCHING, Relaxed);
        }
        want = next;
    }
    state.store(OFF, Relaxed);
}
