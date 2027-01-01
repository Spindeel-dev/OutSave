//! Wczytywanie klipów OutSave i cięcie bez ponownego kodowania.
//!
//! Obraz da się ciąć tylko na klatce kluczowej, więc zostawiamy klatki od poprzedniej kluczowej,
//! a lista edycji w MP4 każe odtwarzaczowi zacząć dokładnie w wybranym miejscu.
use crate::{codec::{Codec, ParamSets}, i18n::{t, tf}, mp4, ring::{Clip, Packet}, spool::Data, AAC_FRAME, SAMPLE_RATE, TICKS_PER_SEC};
use anyhow::{bail, ensure, Context, Result};
use std::{fs::File, io::{Read, Seek, SeekFrom}, path::{Path, PathBuf}, sync::Arc};

pub struct Loaded {
    pub clip: Clip,
    pub names: Vec<String>,
}

/// Dzieci pudełka MP4: (nazwa, zawartość). Uszkodzone rozmiary kończą iterację.
fn boxes(mut d: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        let n = be32(d, 0)? as usize;
        let body = d.get(8..n)?;
        let name = &d[4..8];
        d = &d[n..];
        Some((name, body))
    })
}
fn be32(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?))
}
fn find<'a>(d: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    path.iter().try_fold(d, |d, name| boxes(d).find(|b| b.0 == *name).map(|b| b.1))
}
/// Tabela `n` wpisów po `k` liczb, zaczynająca się po wersji/flagach.
fn table(d: &[u8], k: usize) -> Option<Vec<Vec<u32>>> {
    let n = be32(d, 4)? as usize;
    let rows = d.get(8..8 + n.checked_mul(k * 4)?)?;
    Some(rows.chunks_exact(k * 4).map(|r| (0..k).map(|i| be32(r, i * 4).unwrap()).collect()).collect())
}

/// Tablica poprzedzona 2-bajtową długością; oddaje też resztę.
fn sized(d: &[u8]) -> Option<(Vec<u8>, &[u8])> {
    let n = u16::from_be_bytes(d.get(..2)?.try_into().ok()?) as usize;
    Some((d.get(2..2 + n)?.to_vec(), &d[2 + n..]))
}
fn avcc(c: &[u8]) -> Option<ParamSets> {
    let (sps, rest) = sized(c.get(6..)?)?;
    let (pps, _) = sized(rest.get(1..)?)?;
    Some(ParamSets { sps, pps, ..Default::default() })
}
fn hvcc(c: &[u8]) -> Option<ParamSets> {
    let mut p = ParamSets::new(Codec::Hevc);
    let mut d = c.get(23..)?;
    for _ in 0..c[22] {
        let kind = d.first()? & 0x3f;
        // Nasze pliki mają po jednym nagłówku każdego rodzaju.
        if d.get(1..3)? != [0, 1] {
            return None;
        }
        let (v, rest) = sized(&d[3..])?;
        match kind {
            32 => p.vps = v,
            33 => p.sps = v,
            34 => p.pps = v,
            _ => {}
        }
        d = rest;
    }
    Some(p)
}

struct Raw {
    packets: Vec<Packet>,
    name: String,
    video: Option<(ParamSets, u32, u32)>,
}

fn track(t: &[u8], movie_scale: i64, file: &Arc<File>, len: u64) -> Option<Raw> {
    let mdia = find(t, &[b"mdia"])?;
    let hdlr = find(mdia, &[b"hdlr"])?;
    let is_video = hdlr.get(8..12)? == b"vide";
    let name = String::from_utf8_lossy(hdlr.get(24..)?).trim_end_matches('\0').to_string();
    let media_scale = be32(find(mdia, &[b"mdhd"])?, 12)? as i64;
    let stbl = find(mdia, &[b"minf", b"stbl"])?;
    let get = |n: &[u8; 4]| find(stbl, &[n]);

    let sizes: Vec<u32> = table(&[get(b"stsz")?.get(..4)?, get(b"stsz")?.get(8..)?].concat(), 1)?.into_iter().map(|r| r[0]).collect();
    let chunks: Vec<u64> = match get(b"stco") {
        Some(s) => table(s, 1)?.iter().map(|r| r[0] as u64).collect(),
        None => table(get(b"co64")?, 2)?.iter().map(|r| (r[0] as u64) << 32 | r[1] as u64).collect(),
    };
    let stsc = table(get(b"stsc")?, 3)?;
    let mut offsets = Vec::with_capacity(sizes.len());
    let mut run = 0;
    for (i, &base) in chunks.iter().enumerate() {
        while stsc.get(run + 1).is_some_and(|r| r[0] as usize <= i + 1) {
            run += 1;
        }
        let mut at = base;
        for _ in 0..stsc.get(run)?[1] {
            let Some(&s) = sizes.get(offsets.len()) else { break };
            if at.checked_add(s as u64).is_none_or(|e| e > len) {
                return None;
            }
            offsets.push(at);
            at += s as u64;
        }
    }
    if offsets.len() != sizes.len() || sizes.is_empty() || media_scale <= 0 {
        return None;
    }

    // Przesunięcie z listy edycji: pusta edycja opóźnia, media_time pomija początek.
    let mut shift = 0i64;
    for e in find(t, &[b"edts", b"elst"]).and_then(|e| table(e, 3)).unwrap_or_default() {
        if e[1] == u32::MAX {
            shift += e[0] as i64 * TICKS_PER_SEC / movie_scale;
        } else {
            shift -= e[1] as i64 * TICKS_PER_SEC / media_scale;
            break;
        }
    }
    let expand = |rows: Vec<Vec<u32>>| -> Vec<u32> {
        rows.iter().flat_map(|r| std::iter::repeat_n(r[1], r[0] as usize)).take(sizes.len()).collect()
    };
    let durations = expand(table(get(b"stts")?, 2)?);
    let comp = get(b"ctts").and_then(|c| table(c, 2)).map(expand).unwrap_or_default();
    let keys = get(b"stss").and_then(|s| table(s, 1));
    let mut key = vec![keys.is_none(); sizes.len()];
    for k in keys.iter().flatten() {
        *key.get_mut((k[0] as usize).checked_sub(1)?)? = true;
    }
    let mut dts = 0i64;
    let mut packets = Vec::with_capacity(sizes.len());
    for i in 0..sizes.len() {
        let pts = dts + comp.get(i).map_or(0, |&c| c as i32 as i64);
        packets.push(Packet {
            pts: (pts as i128 * TICKS_PER_SEC as i128 / media_scale as i128) as i64 + shift,
            key: key[i],
            data: Data::Disk { seg: file.clone(), at: offsets[i], len: sizes[i] },
        });
        dts += *durations.get(i)? as i64;
    }

    let stsd = get(b"stsd")?.get(8..)?;
    let video = if is_video {
        let (codec, e) = [(Codec::H264, b"avc1"), (Codec::Hevc, b"hvc1"), (Codec::Av1, b"av01")].into_iter().find_map(|(c, n)| Some((c, find(stsd, &[n])?)))?;
        let wh = be32(e, 24)?;
        let more = e.get(78..)?;
        let params = match codec {
            Codec::H264 => avcc(find(more, &[b"avcC"])?)?,
            Codec::Hevc => hvcc(find(more, &[b"hvcC"])?)?,
            Codec::Av1 => ParamSets { codec, sps: find(more, &[b"av1C"])?.get(4..)?.to_vec(), ..Default::default() },
        };
        Some((params, wh >> 16, wh & 0xFFFF))
    } else {
        // Tylko nasz format dźwięku; inny wymagałby przepisania opisu ścieżki.
        find(stsd, &[b"mp4a"])?;
        if media_scale != SAMPLE_RATE as i64 || durations.iter().any(|&d| d != AAC_FRAME as u32) {
            return None;
        }
        None
    };
    Some(Raw { packets, name, video })
}

pub fn load(path: &Path) -> Result<Loaded> {
    let mut f = File::open(path)?;
    let len = f.metadata()?.len();
    let mut at = 0;
    let moov = loop {
        let mut h = [0u8; 16];
        f.seek(SeekFrom::Start(at))?;
        f.read_exact(&mut h[..8]).context("not a complete MP4 file")?;
        let mut n = be32(&h, 0).unwrap() as u64;
        if n == 1 {
            f.read_exact(&mut h[8..])?;
            n = u64::from_be_bytes(h[8..].try_into().unwrap());
        }
        ensure!(n >= 8 && n <= len - at, "damaged MP4 file");
        if &h[4..8] == b"moov" {
            ensure!(n < 256 << 20, "MP4 header is too large");
            f.seek(SeekFrom::Start(at + 8))?;
            let mut b = vec![0; n as usize - 8];
            f.read_exact(&mut b)?;
            break b;
        }
        at += n;
    };
    let f = Arc::new(f);
    let scale = find(&moov, &[b"mvhd"]).and_then(|m| be32(m, 12)).filter(|&s| s > 0).context("MP4 without a header")? as i64;
    let mut video = None;
    let (mut audio, mut names) = (vec![], vec![]);
    for (_, trak) in boxes(&moov).filter(|b| b.0 == b"trak") {
        let Some(r) = track(trak, scale, &f, len) else { bail!("{}", t("this video wasn't made by OutSave, so it can't be trimmed here")) };
        match r.video {
            Some(v) => video = Some((r.packets, v)),
            None => {
                audio.push(r.packets);
                names.push(r.name);
            }
        }
    }
    let (packets, (params, width, height)) = video.context("the file has no video")?;
    let start = packets[0].pts.max(0);
    Ok(Loaded { clip: Clip { start, video: packets, audio, params, width, height }, names })
}

impl Loaded {
    /// Wycina `[from, to]` sekund. `tracks` to numery ścieżek dźwięku w wybranej kolejności.
    pub fn cut(&self, from: f64, to: f64, tracks: &[usize]) -> Result<Clip> {
        let c = &self.clip;
        let at = |s: f64| c.start + (s * TICKS_PER_SEC as f64) as i64;
        let (a, b) = (at(from.max(0.0)), at(to));
        ensure!(b > a, "empty selection");
        let first = c.video.iter().rposition(|p| p.key && p.pts <= a).unwrap_or(0);
        let video: Vec<_> = c.video[first..].iter().filter(|p| p.pts < b).cloned().collect();
        ensure!(!video.is_empty(), "empty selection");
        let audio = tracks
            .iter()
            .filter_map(|&t| c.audio.get(t))
            .map(|t| {
                let s = t.partition_point(|p| p.pts <= a).saturating_sub(1);
                t[s..].iter().take_while(|p| p.pts < b).cloned().collect()
            })
            .collect();
        Ok(Clip { start: a.max(video[0].pts), video, audio, params: c.params.clone(), width: c.width, height: c.height })
    }

    /// Ścieżki, które razem dają cały dźwięk. "Mix" pomijamy, gdy są jego składniki.
    pub fn stems(&self) -> Vec<usize> {
        let mix = |n: &String| n == "Mix" || n == "Miks";
        let n = self.names.len().min(self.clip.audio.len());
        if n > 1 && mix(&self.names[0]) { (1..n).collect() } else { (0..n.min(1)).collect() }
    }

    pub fn fps(&self) -> u32 {
        let v = &self.clip.video;
        let span = v.last().map_or(0, |b| b.pts - v[0].pts);
        if span <= 0 {
            return 60;
        }
        let real = (v.len() - 1) as f64 * TICKS_PER_SEC as f64 / span as f64;
        // Zgubiona klatka tu i tam nie zmienia nominalnej wartości.
        [24, 30, 60, 120, 144, 240].into_iter().find(|&f| real > f as f64 * 0.9 && real < f as f64 * 1.03).unwrap_or((real.round() as u32).clamp(10, 240))
    }

    /// Średni bitrate obrazu.
    pub fn bitrate(&self) -> u32 {
        let n: u64 = self.clip.video.iter().map(|p| p.data.len() as u64).sum();
        (n as f64 * 8.0 / self.clip.seconds().max(0.1)).min(4e9) as u32
    }

    /// Numer klatki kluczowej, od której trzeba dekodować, żeby zobaczyć chwilę `pts`.
    pub fn key_before(&self, pts: i64) -> usize {
        self.clip.video.iter().rposition(|p| p.key && p.pts <= pts).unwrap_or(0)
    }

    pub fn bytes(c: &Clip) -> u64 {
        c.video.iter().chain(c.audio.iter().flatten()).map(|p| p.data.len() as u64).sum()
    }
}

/// Pierwsza wolna nazwa: "x.mp4", "x (2).mp4"...
pub fn free_name(dir: &Path, base: &str) -> PathBuf {
    (1..)
        .map(|i| if i == 1 { dir.join(format!("{base}.mp4")) } else { dir.join(format!("{base} ({i}).mp4")) })
        .find(|p| !p.exists() && !p.with_extension("tmp").exists())
        .unwrap()
}

/// Pisze do pliku .tmp i dopiero gotowy zmienia na .mp4.
pub fn save(clip: &Clip, names: &[&str], path: &Path) -> Result<u64> {
    std::fs::create_dir_all(path.parent().context("folder")?).context("can't create the clip folder")?;
    let tmp = path.with_extension("tmp");
    let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let r = (|| -> Result<u64> {
        let mut w = std::io::BufWriter::with_capacity(1 << 20, File::create_new(&tmp)?);
        let n = mp4::write(&mut w, clip, names, unix)?;
        drop(w);
        std::fs::rename(&tmp, path)?;
        Ok(n)
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r.with_context(|| tf("could not save {0}", &[path.display().to_string()]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damaged_files_are_refused_without_panic() {
        let mk = |n: usize| (0..n as i64).map(|i| Packet { pts: i * 213_333, key: true, data: vec![7u8; 20].into() }).collect::<Vec<_>>();
        let c = Clip {
            start: 0, video: mk(50), audio: vec![mk(50)], width: 64, height: 64,
            params: ParamSets { sps: vec![0x67, 1, 2, 3], pps: vec![0x68], ..Default::default() },
        };
        let mut good = Vec::new();
        mp4::write(&mut good, &c, &["Gra"], 0).unwrap();
        let p = std::env::temp_dir().join(format!("outsave-zly-{}.mp4", std::process::id()));
        let mut seed = 1u32;
        for i in 0..3000 {
            let mut b = good.clone();
            if i % 5 == 0 {
                b.truncate(i % good.len());
            }
            for _ in 0..3 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let n = b.len().max(1);
                if let Some(x) = b.get_mut(seed as usize % n.min(1400)) {
                    *x = (seed >> 24) as u8;
                }
            }
            std::fs::write(&p, &b).unwrap();
            if let Ok(l) = load(&p) {
                let _ = l.cut(0.2, 0.6, &[0]);
            }
        }
        std::fs::remove_file(p).unwrap();
    }
}
