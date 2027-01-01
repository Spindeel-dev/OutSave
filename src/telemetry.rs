//! Statystyki na żywo. Nagrywarka zapisuje je wprost do pamięci współdzielonej z oknem,
//! więc nie kosztują nic poza kilkoma zapisami liczb.
//! Nowe pola tylko na końcu: wtyczka w Stream Decku może być z poprzedniej wersji.
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

#[repr(C)]
#[derive(Default)]
pub struct Telemetry {
    pub frames: AtomicU64,
    pub encoded: AtomicU64,
    pub dropped: AtomicU64,
    pub late: AtomicU64,
    pub video_bytes: AtomicU64,
    pub ram: AtomicU64,
    pub disk: AtomicU64,
    pub buffer_ms: AtomicU32,
    pub width: AtomicU32,
    pub height: AtomicU32,
    pub hardware: AtomicU32,
    /// Zużycie jednego rdzenia w promilach.
    pub cpu: AtomicU32,
    /// Szczyt głośności 0-32768 od ostatniego odczytu okna.
    pub peak_game: AtomicU32,
    pub peak_mic: AtomicU32,
    pub mic_open: AtomicU32,
    pub mic_muted: AtomicU32,
    pub sound_muted: AtomicU32,
    /// Klatki pokazane na ekranie, licznik.
    pub presents: AtomicU32,
    /// Nagranie ekranu: 0 = brak, 1 = trwa, 2 = wstrzymane.
    pub rec: AtomicU32,
    pub rec_seconds: AtomicU32,
    /// Nazwa karty, UTF-16, po dwa znaki w liczbie.
    pub gpu: [AtomicU32; 32],
    /// Udane i nieudane zapisy klipów, nagrań i zrzutów, liczniki dla Stream Decka.
    pub done: AtomicU32,
    pub failed: AtomicU32,
    /// Połączenie z Discordem, stałe z `discord`.
    pub discord: AtomicU32,
    /// Stałe z `update` i numer nowej wersji.
    pub update: AtomicU32,
    pub update_version: AtomicU32,
    /// Długość klipu w tej grze, sekundy.
    pub seconds: AtomicU32,
    /// Łącze dla serwerów FiveM, stałe z `fivem`.
    pub fivem: AtomicU32,
    /// Łącze z CS2, stałe z `cs2`.
    pub cs2: AtomicU32,
}

impl Telemetry {
    /// Zerowanie przy nowym silniku; nagranie ekranu i wyciszenia go przeżywają.
    pub fn reset(&self) {
        for a in [&self.frames, &self.encoded, &self.dropped, &self.late, &self.video_bytes, &self.ram, &self.disk] {
            a.store(0, Relaxed);
        }
        for a in [&self.buffer_ms, &self.width, &self.height, &self.cpu, &self.peak_game, &self.peak_mic, &self.mic_open] {
            a.store(0, Relaxed);
        }
    }
    pub fn set_gpu(&self, s: &str) {
        let mut u = s.encode_utf16();
        for a in &self.gpu {
            let (x, y) = (u.next().unwrap_or(0), u.next().unwrap_or(0));
            a.store((x as u32) << 16 | y as u32, Relaxed);
        }
    }
    pub fn gpu(&self) -> String {
        let u: Vec<u16> = self.gpu.iter().map(|a| a.load(Relaxed)).flat_map(|v| [(v >> 16) as u16, v as u16]).take_while(|&c| c != 0).collect();
        String::from_utf16_lossy(&u)
    }
}
