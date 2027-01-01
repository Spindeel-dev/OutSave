//! Części niezależne od systemu (testowane także poza Windows) + moduł `win`.
pub mod chime;
pub mod codec;
pub mod config;
pub mod cs2;
pub mod deck;
pub mod discord;
pub mod edit;
pub mod export;
pub mod fivem;
pub mod games;
pub mod hdr;
pub mod i18n;
pub mod montage;
pub mod mp4;
pub mod record;
pub mod ring;
pub mod send;
pub mod spool;
pub mod store;
pub mod stretch;
pub mod telemetry;
pub mod timeline;
pub mod toast;
pub mod ui;
pub mod update;
pub mod yuv;
#[cfg(windows)]
pub mod win;

/// Jednostka czasu w całym programie: 100 ns (tak liczy zegar QPC w Media Foundation i WASAPI).
pub const TICKS_PER_SEC: i64 = 10_000_000;
/// Dłuższa przerwa w pracy wątku oznacza uśpienie komputera: zaczynamy bufor od nowa.
pub const SLEEP_GAP: i64 = 5 * TICKS_PER_SEC;
pub const SAMPLE_RATE: u32 = 48_000;
pub const AAC_FRAME: usize = 1024;
