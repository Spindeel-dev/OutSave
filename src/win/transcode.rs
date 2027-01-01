//! Eksport z edytora: dekoder -> kadr i skala -> koder, a dźwięk miksowany z osobnych ścieżek.
use super::{aac::Aac, encoder::Encoder, player::Decoder, sound::Mixer};
use crate::{
    edit::{self, Loaded},
    export::{scale, Pacer, Plan},
    record::{self, Msg},
    ring::{Clip, Packet},
    stretch::Stretch,
    yuv::Nv12,
    AAC_FRAME, SAMPLE_RATE, TICKS_PER_SEC,
};
use anyhow::{bail, Context, Result};
use std::{path::Path, sync::{mpsc, Arc}};
use windows::Win32::Media::MediaFoundation::*;

/// `progress` dostaje 0-1 i zwraca `false`, żeby przerwać.
pub fn run(l: Arc<Loaded>, plan: &Plan, to: &Path, progress: &(dyn Fn(f32) -> bool + Sync)) -> Result<()> {
    unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL)? };
    if plan.copies() {
        let (a, b) = plan.parts[0];
        // Oryginalny miks kopiujemy bez zmian, chyba że ktoś ruszył suwaki głośności.
        let own = plan.sound && !plan.plain_sound();
        let tracks: Vec<usize> = if plan.sound && !own && !l.clip.audio.is_empty() { vec![0] } else { vec![] };
        let mut c: Clip = l.cut(a, b, &tracks)?;
        if own {
            // Od rzeczywistego początku wycinka, który bywa o część klatki późniejszy.
            let shift = (c.start - l.clip.start) as f64 / TICKS_PER_SEC as f64;
            let exact = Plan { parts: vec![(shift, b)], ..plan.clone() };
            let start = c.start;
            c.audio = vec![audio(&l, &exact)?.into_iter().map(|p| Packet { pts: p.pts + start, ..p }).collect()];
        }
        progress(0.5);
        let name = l.names.first().map_or("Mix", |n| n.as_str());
        edit::save(&c, &[name], to)?;
        progress(1.0);
        return Ok(());
    }
    let sound = if plan.sound && !l.clip.audio.is_empty() { audio(&l, plan)? } else { vec![] };
    let (sw, sh) = (l.clip.width, l.clip.height);
    let size = plan.size(sw, sh);
    let out = Target { size, fps: plan.fps, bitrate: plan.bitrate, seconds: plan.seconds(), to };
    render(&out, &sound, progress, &mut |sink| frames(&l, plan, plan.crop(sw, sh), size, sink))
}

/// Parametry pliku wynikowego.
pub struct Target<'a> {
    pub size: (u32, u32),
    pub fps: u32,
    pub bitrate: u32,
    pub seconds: f64,
    pub to: &'a Path,
}
/// Odbiorca klatek NV12: (obraz, numer).
pub type Sink<'a> = &'a mut dyn FnMut(&[u8], u64) -> Result<()>;
/// Źródło klatek; przy drugiej próbie jest wołane od nowa.
pub type Source<'a> = &'a mut dyn FnMut(Sink) -> Result<()>;

/// Koduje na karcie graficznej, a gdy to się nie uda, na procesorze.
pub fn render(t: &Target, sound: &[Packet], progress: &(dyn Fn(f32) -> bool + Sync), source: Source) -> Result<()> {
    let mut last = None;
    for hardware in [true, false] {
        match video(t, sound, hardware, progress, source) {
            Ok(()) => return Ok(()),
            Err(e) if hardware && !e.to_string().contains(STOPPED) => {
                super::log(&format!("export on the graphics card: {e:#}; trying the CPU"));
                last = Some(e);
            }
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap())
}

pub const STOPPED: &str = "export cancelled";

/// Cały dźwięk wyniku, zakodowany, z czasem liczonym od zera.
fn audio(l: &Arc<Loaded>, plan: &Plan) -> Result<Vec<Packet>> {
    aac(&mut |sink| pcm(l, plan, sink))
}

/// Koduje dźwięk, który `source` oddaje kawałkami.
pub fn aac(source: &mut dyn FnMut(&mut dyn FnMut(&[[i16; 2]]) -> Result<()>) -> Result<()>) -> Result<Vec<Packet>> {
    let mut enc = Aac::new()?;
    let (mut out, mut fifo) = (Vec::new(), Vec::new());
    // Koder dokłada na początku jedną ramkę rozbiegu, więc cofamy o nią czas.
    let mut n = -1i64;
    let mut push = |fifo: &mut Vec<[i16; 2]>| -> Result<()> {
        let whole = fifo.len() / AAC_FRAME * AAC_FRAME;
        for c in fifo[..whole].chunks(AAC_FRAME) {
            enc.encode(c, |d| {
                out.push(Packet { pts: n * AAC_FRAME as i64 * TICKS_PER_SEC / SAMPLE_RATE as i64, key: true, data: d.into() });
                n += 1;
            })?;
        }
        fifo.drain(..whole);
        Ok(())
    };
    source(&mut |p| {
        fifo.extend_from_slice(p);
        push(&mut fifo)
    })?;
    fifo.resize(fifo.len().next_multiple_of(AAC_FRAME) + AAC_FRAME, [0, 0]);
    push(&mut fifo)?;
    Ok(out)
}

/// Zmiksowany dźwięk wszystkich fragmentów w docelowym tempie, kawałek po kawałku.
pub fn pcm(l: &Arc<Loaded>, plan: &Plan, sink: &mut dyn FnMut(&[[i16; 2]]) -> Result<()>) -> Result<()> {
    let mut mix = Mixer::new(l, &l.stems())?;
    let (mut total, mut done) = (0.0, 0usize);
    let (mut raw, mut part) = (Vec::new(), Vec::new());
    for &(a, b) in &plan.parts {
        mix.seek((a * SAMPLE_RATE as f64) as i64)?;
        total += (b - a) / plan.speed * SAMPLE_RATE as f64;
        let mut stretch = Stretch::new(plan.speed);
        // Fragment kończy się dokładnie tam, gdzie obraz, więc błędy zaokrągleń się nie sumują.
        while done < total as usize {
            raw.clear();
            mix.take(8192, &plan.gains, &mut raw)?;
            part.clear();
            stretch.push(&raw, &mut part);
            part.truncate(total as usize - done);
            done += part.len();
            sink(&part)?;
        }
    }
    Ok(())
}

fn video(t: &Target, sound: &[Packet], hardware: bool, progress: &(dyn Fn(f32) -> bool + Sync), source: Source) -> Result<()> {
    let to = t.to;
    let mut enc = Encoder::for_export(t.size, t.fps, t.bitrate, hardware)?;
    let (tx, rx) = mpsc::sync_channel::<Msg>(256);
    let path = to.to_path_buf();
    let tracks = usize::from(!sound.is_empty());
    let writer = std::thread::spawn(move || {
        record::run(rx, &path, &["Mix"][..tracks])
    });
    let r = encode(t, sound, &mut enc, &tx, progress, source);
    let _ = tx.send(Msg::Finish);
    drop(tx);
    let saved = writer.join().map_err(|_| anyhow::anyhow!("writer stopped"))?;
    if let Err(e) = r {
        if saved.is_ok() {
            let _ = std::fs::remove_file(to);
        }
        return Err(e);
    }
    saved.map(drop)
}

fn encode(
    t: &Target, sound: &[Packet], enc: &mut Encoder, tx: &mpsc::SyncSender<Msg>,
    progress: &(dyn Fn(f32) -> bool + Sync), source: Source,
) -> Result<()> {
    let (w, h) = t.size;
    let mut params = Default::default();
    let mut heard = 0;
    let mut forward = |enc: &Encoder, out: &mut Vec<super::encoder::Encoded>| -> Result<()> {
        for e in out.drain(..) {
            if params != enc.params {
                params = enc.params.clone();
                tx.send(Msg::Params(params.clone(), w, h)).ok().context("writing the file")?;
            }
            let pts = e.pts;
            tx.send(Msg::Video(Packet { pts, key: e.unit.key, data: e.unit.data.into() })).ok().context("writing the file")?;
            while sound.get(heard).is_some_and(|p| p.pts <= pts) {
                tx.send(Msg::Audio(0, sound[heard].clone())).ok().context("writing the file")?;
                heard += 1;
            }
        }
        Ok(())
    };
    let mut out = Vec::new();
    let total = t.seconds;
    let sec = |t: i64| t as f64 / TICKS_PER_SEC as f64;
    source(&mut |nv12, n| {
        let pts = (n as i128 * TICKS_PER_SEC as i128 / t.fps as i128) as i64;
        enc.submit_wait(nv12, pts, &mut out)?;
        forward(enc, &mut out)?;
        if n % 15 == 0 && !progress((sec(pts) / total).min(0.99) as f32) {
            bail!(STOPPED);
        }
        Ok(())
    })?;
    enc.finish(&mut out)?;
    forward(enc, &mut out)?;
    // Końcówka dźwięku po ostatniej klatce.
    for p in sound.iter().skip(heard).take_while(|p| p.pts < (total * TICKS_PER_SEC as f64) as i64) {
        let _ = tx.send(Msg::Audio(0, p.clone()));
    }
    progress(1.0);
    Ok(())
}

/// Klatki wyniku w NV12, po kolei: `sink(obraz, numer)`.
pub fn frames(l: &Loaded, plan: &Plan, crop: (u32, u32, u32, u32), (w, h): (u32, u32), sink: Sink) -> Result<()> {
    let mut dec = unsafe { Decoder::new(l)? };
    let mut pacer = Pacer::new(plan.fps, l.fps() as f64 * plan.speed);
    // Ostatnia klatka; wychodzi dopiero, gdy znamy czas następnej.
    let mut held: Option<Vec<u8>> = None;
    let mut before = 0.0; // długość wcześniejszych fragmentów w pliku wynikowym
    for &(a, b) in &plan.parts {
        let at = |s: f64| l.clip.start + (s * TICKS_PER_SEC as f64) as i64;
        let (from, end) = (at(a), at(b));
        unsafe { dec.flush()? };
        let mut i = l.key_before(from);
        let mut over = false;
        while !over {
            let mut got: Vec<(i64, Vec<u8>)> = Vec::new();
            let mut take = |pts: i64, f: Nv12| {
                if pts >= end {
                    over = true;
                } else if f.valid() && pts > from - TICKS_PER_SEC / 8 {
                    // Wcześniejsze klatki są potrzebne tylko dekoderowi.
                    let mut v = Vec::new();
                    scale(&f, crop, w as usize, h as usize, &mut v);
                    got.push((pts, v));
                }
            };
            if i < l.clip.video.len() {
                unsafe { dec.feed(l, i, &mut take)? };
                i += 1;
            } else {
                unsafe { dec.drain(&mut take)? };
                over = true;
            }
            for (pts, v) in got {
                let t = before + ((pts - from) as f64 / TICKS_PER_SEC as f64).max(0.0) / plan.speed;
                if let Some(old) = &held {
                    for n in pacer.until(t) {
                        sink(old, n)?;
                    }
                }
                held = Some(v);
            }
        }
        before += (b - a) / plan.speed;
        if let Some(old) = &held {
            for n in pacer.until(before) {
                sink(old, n)?;
            }
        }
    }
    Ok(())
}
