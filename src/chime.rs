//! Dźwięk zapisania klipu, liczony w programie, więc nie potrzebuje pliku ani cudzej licencji.
use crate::SAMPLE_RATE;
use std::{f32::consts::TAU, sync::OnceLock};

/// Dwie krótkie, wznoszące się nuty: (początek w sekundach, częstotliwość, głośność).
const NOTES: [(f32, f32, f32); 2] = [(0.0, 1046.5, 0.8), (0.085, 1568.0, 1.0)];
const SECONDS: f32 = 0.6;
const VOLUME: f32 = 0.24;

fn samples() -> Vec<[i16; 2]> {
    (0..(SECONDS * SAMPLE_RATE as f32) as usize)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            let v: f32 = NOTES
                .iter()
                .filter(|n| t >= n.0)
                .map(|&(from, hz, loud)| {
                    let t = t - from;
                    let tone = |k: f32, a: f32, fade: f32| a * (TAU * hz * k * t).sin() * (-t / fade).exp();
                    // Wyższe tony gasną szybciej, jak w dzwonku.
                    (tone(1.0, 1.0, 0.12) + tone(2.0, 0.3, 0.05) + tone(3.0, 0.12, 0.025)) * loud * (t / 0.004).min(1.0)
                })
                .sum();
            [(v * VOLUME * ((SECONDS - t) / 0.05).min(1.0) * 32767.0).clamp(-32768.0, 32767.0) as i16; 2]
        })
        .collect()
}

/// Gotowy plik WAV w pamięci, ważny do końca programu.
pub fn clip_saved() -> &'static [u8] {
    static W: OnceLock<Vec<u8>> = OnceLock::new();
    W.get_or_init(|| wav(&samples()))
}

/// Dźwięk stereo 16-bit jako plik WAV.
pub fn wav(s: &[[i16; 2]]) -> Vec<u8> {
    let bytes = s.len() as u32 * 4;
    let mut w = Vec::with_capacity(44 + bytes as usize);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + bytes).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    for v in [1u16, 2] { w.extend_from_slice(&v.to_le_bytes()) }
    for v in [SAMPLE_RATE, SAMPLE_RATE * 4] { w.extend_from_slice(&v.to_le_bytes()) }
    for v in [4u16, 16] { w.extend_from_slice(&v.to_le_bytes()) }
    w.extend_from_slice(b"data");
    w.extend_from_slice(&bytes.to_le_bytes());
    w.extend(s.iter().flatten().flat_map(|v| v.to_le_bytes()));
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chime() {
        let s = samples();
        let peak = s.iter().map(|v| v[0].unsigned_abs()).max().unwrap();
        assert!((5000..16000).contains(&peak), "{peak}");
        assert!(s[0][0] == 0 && s.last().unwrap()[0].abs() < 50, "bez trzasku na końcach");
        let w = clip_saved();
        assert_eq!((&w[..4], &w[36..40], w.len()), (&b"RIFF"[..], &b"data"[..], 44 + s.len() * 4));
        if let Ok(p) = std::env::var("OUTSAVE_CHIME") {
            std::fs::write(p, w).unwrap();
        }
    }
}
