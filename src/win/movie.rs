//! Montaż kilku klipów: dekodowanie po kolei, przejścia, muzyka i jeden plik na końcu.
use super::{transcode::{self, Target}, wide};
use crate::{export::Plan, montage::{self, Joiner, Movie, Resampler}, SAMPLE_RATE};
use anyhow::{bail, ensure, Context, Result};
use std::path::Path;
use windows::{core::PCWSTR, Win32::Media::MediaFoundation::*};

pub fn run(m: &Movie, to: &Path, progress: &(dyn Fn(f32) -> bool + Sync)) -> Result<()> {
    unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL)? };
    ensure!(!m.items.is_empty() && m.length() <= montage::LONGEST, "wrong length");
    // Dźwięk to mała część pracy, więc dostaje pierwsze 10 procent paska.
    if !progress(0.01) {
        bail!(transcode::STOPPED);
    }
    let music = match &m.music {
        Some(p) => music(p).with_context(|| p.file_name().unwrap_or_default().to_string_lossy().to_string())?,
        None => vec![],
    };
    let pcm = montage::soundtrack(m, &music, |i, n| -> Result<Vec<[i16; 2]>> {
        if !progress(0.02 + 0.06 * i as f32 / m.items.len() as f32) {
            bail!(transcode::STOPPED);
        }
        let it = &m.items[i];
        if it.l.clip.audio.is_empty() {
            return Ok(vec![]);
        }
        let mut v = Vec::with_capacity(n);
        transcode::pcm(&it.l, &plan(it, m), &mut |p| {
            v.extend_from_slice(p);
            Ok(())
        })?;
        Ok(v)
    })?;
    let sound = if pcm.iter().all(|f| *f == [0, 0]) { vec![] } else { transcode::aac(&mut |sink| pcm.chunks(48_000).try_for_each(|c| sink(c)))? };
    drop((pcm, music));
    let size = m.size();
    let out = Target { size, fps: m.fps, bitrate: m.bitrate, seconds: m.length(), to };
    transcode::render(&out, &sound, &|p| progress(0.1 + 0.9 * p), &mut |sink| {
        let mut join = Joiner::new(m.segs(), m.transition);
        let mut n = 0u64;
        let mut put = |f: &[u8]| -> Result<()> {
            sink(f, n)?;
            n += 1;
            Ok(())
        };
        for it in &m.items {
            let p = plan(it, m);
            // Klip o innych proporcjach wypełnia kadr, a wystające brzegi są obcięte.
            let crop = Plan { aspect: Some(size), ..p.clone() }.crop(it.l.clip.width, it.l.clip.height);
            transcode::frames(&it.l, &p, crop, size, &mut |f, _| join.push(f, &mut put))?;
            ensure!(join.next(&mut put)?, "a clip has no picture");
        }
        Ok(())
    })
}

fn plan(it: &montage::Item, m: &Movie) -> Plan {
    Plan { parts: vec![it.part], fps: m.fps, copy: false, ..Plan::whole(&it.l) }
}

/// Cały plik z muzyką w 48 kHz stereo. Czyta wszystko, co umie Windows, także dźwięk z filmu.
pub fn music(p: &Path) -> Result<Vec<[i16; 2]>> {
    const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        let path = wide(&p.to_string_lossy());
        let r = MFCreateSourceReaderFromURL(PCWSTR(path.as_ptr()), None).context("Windows can't open this music file")?;
        r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        r.SetStreamSelection(AUDIO, true)?;
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
        r.SetCurrentMediaType(AUDIO, None, &t).context("Windows can't play this music file")?;
        let now = || -> Result<Resampler> {
            let t = r.GetCurrentMediaType(AUDIO)?;
            Ok(Resampler::new(t.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?, t.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)? as usize))
        };
        let mut rs = now()?;
        let mut out = Vec::new();
        loop {
            let (mut flags, mut s) = (0u32, None);
            r.ReadSample(AUDIO, 0, None, Some(&mut flags), None, Some(&mut s))?;
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                rs = now()?;
            }
            if let Some(s) = s {
                let b = s.ConvertToContiguousBuffer()?;
                let (mut q, mut n) = (std::ptr::null_mut(), 0);
                b.Lock(&mut q, None, Some(&mut n))?;
                let v: Vec<f32> = std::slice::from_raw_parts(q, n as usize).chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
                b.Unlock()?;
                rs.push(&v, &mut out);
            }
            // Dłuższej muzyki niż sam film i tak nie usłyszymy.
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 || out.len() > montage::LONGEST as usize * SAMPLE_RATE as usize {
                break;
            }
        }
        ensure!(!out.is_empty(), "the music file is empty");
        Ok(out)
    }
}
