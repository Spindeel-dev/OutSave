//! Bufor ostatnich sekund. Trzyma już skompresowane pakiety, więc minuta nagrania zajmuje
//! tyle co gotowy plik. Starszą część długiego bufora przenosi na dysk `spool`.
use crate::{codec::ParamSets, record::Msg, spool::{Data, RAM_SECONDS}, TICKS_PER_SEC};
use std::{collections::VecDeque, sync::{mpsc::Sender, Arc}};

#[derive(Clone)]
pub struct Packet {
    pub pts: i64,
    pub key: bool,
    pub data: Data,
}

#[derive(Default)]
struct Track {
    q: VecDeque<Packet>,
    /// Ile pakietów już wypadło z przodu. Daje pakietom stałe numery.
    popped: u64,
    /// Numer pierwszego pakietu, który nie jest jeszcze na dysku.
    unspooled: u64,
    ram: usize,
    disk: usize,
}

impl Track {
    fn push(&mut self, p: Packet) {
        self.ram += p.data.len();
        self.q.push_back(p);
    }

    fn pop(&mut self, n: usize) {
        for p in self.q.drain(..n) {
            match p.data {
                Data::Mem(d) => self.ram -= d.len(),
                Data::Disk { len, .. } => self.disk -= len as usize,
            }
        }
        self.popped += n as u64;
        self.unspooled = self.unspooled.max(self.popped);
    }
}

pub struct Batch {
    pub track: usize,
    pub first: u64,
    pub data: Vec<Arc<[u8]>>,
}

pub struct Ring {
    keep: i64,
    ram_only: bool,
    /// Ścieżka 0 to obraz, kolejne to dźwięk.
    tracks: Vec<Track>,
    pub params: ParamSets,
    pub width: u32,
    pub height: u32,
    /// Trwające nagranie ekranu dostaje te same pakiety co bufor.
    pub tap: Option<Sender<Msg>>,
}

/// Niezależna kopia do zapisu. Dane pakietów są współdzielone, nie kopiowane.
pub struct Clip {
    /// Chwila, od której widać klip. Wcześniejsze klatki są potrzebne tylko dekoderowi.
    pub start: i64,
    pub video: Vec<Packet>,
    pub audio: Vec<Vec<Packet>>,
    pub params: ParamSets,
    pub width: u32,
    pub height: u32,
}

impl Clip {
    pub fn seconds(&self) -> f64 {
        match (self.video.first(), self.video.last()) {
            (Some(_), Some(b)) => (b.pts - self.start) as f64 / TICKS_PER_SEC as f64,
            _ => 0.0,
        }
    }
}

impl Ring {
    pub fn new(seconds: u32, audio_tracks: usize) -> Self {
        Ring {
            keep: seconds as i64 * TICKS_PER_SEC,
            ram_only: false,
            tracks: (0..=audio_tracks).map(|_| Track::default()).collect(),
            params: ParamSets::default(),
            width: 0,
            height: 0,
            tap: None,
        }
    }

    fn tell(&mut self, m: Msg) {
        if self.tap.as_ref().is_some_and(|t| t.send(m).is_err()) {
            self.tap = None;
        }
    }

    /// Zaczyna nagranie do pliku.
    pub fn attach(&mut self, tx: Sender<Msg>) {
        let _ = tx.send(Msg::Params(self.params.clone(), self.width, self.height));
        self.tap = Some(tx);
    }

    pub fn set_params(&mut self, p: &ParamSets) {
        if self.params != *p {
            self.params = p.clone();
            self.tell(Msg::Params(p.clone(), self.width, self.height));
        }
    }

    /// Zmiana długości w trakcie nagrywania, bez utraty tego, co już jest.
    pub fn set_seconds(&mut self, seconds: u32) {
        let s = if self.ram_only { seconds.min(RAM_SECONDS) } else { seconds };
        self.keep = s as i64 * TICKS_PER_SEC;
    }

    /// Dysk zawiódł: skracamy bufor, żeby nie zapchać pamięci.
    pub fn ram_only(&mut self) {
        self.ram_only = true;
        self.set_seconds((self.keep / TICKS_PER_SEC) as u32);
    }

    pub fn wants_disk(&self) -> bool {
        self.keep > RAM_SECONDS as i64 * TICKS_PER_SEC
    }

    pub fn push_video(&mut self, p: Packet) {
        if self.tap.is_some() {
            self.tell(Msg::Video(p.clone()));
        }
        if self.tracks[0].q.is_empty() && !p.key {
            return; // bez klatki kluczowej nie da się zacząć odtwarzania
        }
        let cutoff = p.pts - self.keep;
        let v = &mut self.tracks[0];
        v.push(p);
        // Usuwamy całe grupy klatek: dopiero gdy następna klatka kluczowa też jest za stara.
        while let Some(next) = v.q.iter().skip(1).position(|q| q.key) {
            if v.q[next + 1].pts > cutoff {
                break;
            }
            v.pop(next + 1);
        }
        let start = v.q[0].pts - TICKS_PER_SEC / 10;
        for t in &mut self.tracks[1..] {
            let n = t.q.iter().take_while(|q| q.pts < start).count();
            t.pop(n);
        }
    }

    pub fn push_audio(&mut self, track: usize, p: Packet) {
        if self.tap.is_some() {
            self.tell(Msg::Audio(track, p.clone()));
        }
        let limit = p.pts - self.keep - 10 * TICKS_PER_SEC;
        let t = &mut self.tracks[track + 1];
        t.push(p);
        let n = t.q.iter().take_while(|q| q.pts < limit).count();
        t.pop(n);
    }

    /// Po uśpieniu komputera stare pakiety nie łączą się już z nowymi.
    pub fn clear(&mut self) {
        self.tell(Msg::Gap);
        for t in &mut self.tracks {
            t.pop(t.q.len());
        }
    }

    pub fn spool_batches(&self) -> Vec<Batch> {
        let Some(newest) = self.tracks[0].q.back() else { return vec![] };
        let limit = newest.pts - 3 * TICKS_PER_SEC;
        self.tracks
            .iter()
            .enumerate()
            .map(|(track, t)| Batch {
                track,
                first: t.unspooled,
                data: t
                    .q
                    .iter()
                    .skip((t.unspooled - t.popped) as usize)
                    .take_while(|p| p.pts < limit)
                    .map_while(|p| if let Data::Mem(d) = &p.data { Some(d.clone()) } else { None })
                    .collect(),
            })
            .filter(|b| !b.data.is_empty())
            .collect()
    }

    pub fn spooled(&mut self, track: usize, first: u64, moved: Vec<Data>) {
        let t = &mut self.tracks[track];
        for (n, d) in (first..).zip(moved) {
            // Pakiety, które w trakcie zapisu wypadły z bufora, pomijamy.
            if let Some(p) = n.checked_sub(t.popped).and_then(|i| t.q.get_mut(i as usize)) {
                let (old, new) = (p.data.len(), d.len());
                t.ram -= old;
                t.disk += new;
                p.data = d;
                t.unspooled = n + 1;
            }
        }
    }

    /// (w pamięci, na dysku)
    pub fn bytes(&self) -> (usize, usize) {
        self.tracks.iter().fold((0, 0), |b, t| (b.0 + t.ram, b.1 + t.disk))
    }

    pub fn seconds(&self) -> f64 {
        let v = &self.tracks[0].q;
        v.front().zip(v.back()).map_or(0.0, |(a, b)| (b.pts - a.pts) as f64 / TICKS_PER_SEC as f64)
    }

    pub fn snapshot(&self) -> Option<Clip> {
        let v = &self.tracks[0].q;
        let (first, last) = (v.front()?.pts, v.back()?.pts);
        if !self.params.complete() {
            return None;
        }
        let audio = self.tracks[1..]
            .iter()
            .map(|t| {
                // Pakiet zaczynający się tuż przed obrazem, żeby nie było ciszy na starcie.
                let from = t.q.partition_point(|p| p.pts <= first).saturating_sub(1);
                t.q.iter().skip(from).take_while(|p| p.pts <= last).cloned().collect()
            })
            .collect();
        Some(Clip {
            start: first,
            video: v.iter().cloned().collect(),
            audio,
            params: self.params.clone(),
            width: self.width,
            height: self.height,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{mp4, spool::Spooler};
    use std::sync::Mutex;

    const F: i64 = TICKS_PER_SEC / 60;

    fn p(pts: i64, key: bool, n: usize) -> Packet {
        Packet { pts, key, data: vec![(pts / F) as u8; n].into() }
    }
    fn ring(sec: u32) -> Ring {
        let mut r = Ring::new(sec, 1);
        r.params = ParamSets { sps: vec![0x67, 1, 2, 3], pps: vec![0x68], ..Default::default() };
        (r.width, r.height) = (64, 64);
        r
    }
    fn feed(r: &Mutex<Ring>, i: i64) {
        let mut r = r.lock().unwrap();
        r.push_video(p(i * F, i % 60 == 0, 50 + (i % 7) as usize));
        r.push_audio(0, p(i * F + 7, true, 9));
    }
    fn file(r: &Mutex<Ring>) -> Vec<u8> {
        let mut v = Vec::new();
        let c = r.lock().unwrap().snapshot().unwrap();
        mp4::write(&mut v, &c, &["Gra"], 0).unwrap();
        v
    }

    #[test]
    fn keeps_requested_length_and_starts_on_keyframe() {
        let r = Mutex::new(ring(10));
        r.lock().unwrap().push_video(p(-5, false, 1));
        assert!(r.lock().unwrap().snapshot().is_none());
        (0..6000).for_each(|i| feed(&r, i));
        let c = r.lock().unwrap().snapshot().unwrap();
        assert!(c.video[0].key);
        assert!((10.0..=11.1).contains(&c.seconds()), "{}", c.seconds());
        assert!(c.audio[0][0].pts <= c.video[0].pts);
        assert!(c.video[0].pts - c.audio[0][0].pts <= F);
    }

    #[test]
    fn twenty_minutes_on_disk_equal_ram_copy() {
        let dir = std::env::temp_dir().join(format!("outsave-test-{}", std::process::id()));
        let (disk, ram) = (Mutex::new(ring(1200)), Mutex::new(ring(1200)));
        let mut s = Spooler::new(dir.clone());
        for i in 0..60 * 1500 {
            feed(&disk, i);
            feed(&ram, i);
            if i % 61 == 0 {
                s.step(&disk).unwrap();
            }
        }
        let (mem, on_disk) = disk.lock().unwrap().bytes();
        assert!(mem < 25_000 && on_disk > 3_000_000, "{mem} {on_disk}");
        assert!(file(&disk) == file(&ram));
        // Skrócenie na żywo zostawia ostatnie sekundy, wyczyszczenie w trakcie nie myli numeracji.
        disk.lock().unwrap().set_seconds(30);
        feed(&disk, 90_000);
        assert!(disk.lock().unwrap().snapshot().unwrap().seconds() < 32.0);
        disk.lock().unwrap().set_seconds(300);
        let stale = disk.lock().unwrap().spool_batches();
        disk.lock().unwrap().clear();
        (90_060..91_000).for_each(|i| feed(&disk, i));
        for b in stale {
            let bogus = b.data.iter().map(|_| Data::from(vec![9u8; 1])).collect();
            disk.lock().unwrap().spooled(b.track, b.first, bogus);
        }
        assert!(disk.lock().unwrap().snapshot().unwrap().video.iter().all(|p| p.data.len() >= 50));
        drop((s, disk));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        let _ = std::fs::remove_dir(dir);
    }
}
