//! Pilnuje, żeby dźwięk nie rozjechał się z obrazem.
//!
//! WASAPI w trybie loopback nie oddaje nic, gdy nic nie gra, a zegar karty dźwiękowej
//! nie jest równy zegarowi systemu. Dlatego każda paczka trafia na miejsce wynikające
//! z jej znacznika czasu: dziury wypełnia cisza, a nadmiar jest obcinany.
use crate::{SAMPLE_RATE, TICKS_PER_SEC};
use std::collections::VecDeque;

/// Tyle rozjazdu (próbki, 30 ms) tolerujemy bez korekty, żeby nie było trzasków.
const SLACK: i64 = SAMPLE_RATE as i64 * 30 / 1000;

pub struct Timeline {
    t0: i64,
    /// Liczba ramek stereo dodanych od `t0`.
    written: i64,
    pub fifo: VecDeque<[i16; 2]>,
}

impl Timeline {
    pub fn new(t0: i64) -> Self {
        Timeline { t0, written: 0, fifo: VecDeque::new() }
    }

    fn index(&self, t: i64) -> i64 {
        ((t - self.t0) as i128 * SAMPLE_RATE as i128 / TICKS_PER_SEC as i128) as i64
    }

    fn silence(&mut self, n: i64) {
        if n > 0 {
            self.fifo.extend(std::iter::repeat_n([0, 0], n as usize));
            self.written += n;
        }
    }

    pub fn push(&mut self, time: i64, mut frames: &[[i16; 2]]) {
        let diff = self.index(time) - self.written;
        if diff > SLACK {
            self.silence(diff);
        } else if diff < -SLACK {
            let cut = ((-diff) as usize).min(frames.len());
            frames = &frames[cut..];
        }
        self.fifo.extend(frames.iter().copied());
        self.written += frames.len() as i64;
    }

    /// Dopełnia ciszą do chwili `time`, jeśli źródło milczy.
    pub fn fill_to(&mut self, time: i64) {
        self.silence(self.index(time) - self.written);
    }
}

pub fn mix(a: [i16; 2], b: [i16; 2], gain_b: f32) -> [i16; 2] {
    let m = |x: i16, y: i16| (x as f32 + y as f32 * gain_b).clamp(-32768.0, 32767.0) as i16;
    [m(a[0], b[0]), m(a[1], b[1])]
}

#[cfg(test)]
mod tests {
    use super::*;
    const MS: i64 = TICKS_PER_SEC / 1000;

    #[test]
    fn gap_becomes_silence_and_jitter_is_ignored() {
        let mut t = Timeline::new(0);
        let block = [[5i16, 5]; 480]; // 10 ms
        t.push(0, &block);
        t.push(12 * MS, &block); // 2 ms drgania: bez zmian
        assert_eq!(t.fifo.len(), 960);
        t.push(1000 * MS, &block);
        assert_eq!(t.fifo.len(), 48_480);
        assert_eq!(t.fifo[47_999], [0, 0]);
        assert_eq!(t.fifo[48_000], [5, 5]);
    }

    #[test]
    fn long_drift_stays_bounded() {
        // Karta dźwiękowa 0,1% za szybka przez godzinę.
        let mut t = Timeline::new(0);
        let block = [[1i16, 1]; 480];
        for i in 0..360_000i64 {
            t.push(i * 9_990 * 10, &block);
            t.fifo.clear();
        }
        let expect = 360_000i64 * 480 * 999 / 1000;
        assert!((t.written - expect).abs() < SLACK + 960, "{}", t.written - expect);
    }

    #[test]
    fn mixing_saturates() {
        assert_eq!(mix([30000, -30000], [30000, -30000], 1.0), [32767, -32768]);
        assert_eq!(mix([100, 0], [100, 0], 0.5), [150, 0]);
    }
}
