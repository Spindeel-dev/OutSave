//! Koder AAC wbudowany w Windows (192 kb/s, 48 kHz, stereo).
use crate::{AAC_FRAME, SAMPLE_RATE};
use anyhow::{Context, Result};
use std::mem::ManuallyDrop;
use windows::Win32::{
    Media::MediaFoundation::*,
    System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
};

pub struct Aac {
    mft: IMFTransform,
    out: IMFSample,
    out_buf: IMFMediaBuffer,
    fed: i64,
}

impl Aac {
    pub fn new() -> Result<Aac> {
        unsafe {
            let mft: IMFTransform =
                CoCreateInstance(&AACMFTEncoder, None, CLSCTX_INPROC_SERVER).context("Windows has no AAC encoder")?;
            let ty = |sub, bytes| -> windows::core::Result<IMFMediaType> {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                t.SetGUID(&MF_MT_SUBTYPE, &sub)?;
                t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, SAMPLE_RATE)?;
                t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bytes)?;
                Ok(t)
            };
            let pcm = ty(MFAudioFormat_PCM, SAMPLE_RATE * 4)?;
            pcm.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
            let aac = ty(MFAudioFormat_AAC, 24_000)?;
            aac.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
            mft.SetInputType(0, &pcm, 0).context("AAC: input format")?;
            mft.SetOutputType(0, &aac, 0).context("AAC: output format")?;
            let info = mft.GetOutputStreamInfo(0)?;
            let out_buf = MFCreateMemoryBuffer(info.cbSize.max(8192))?;
            let out = MFCreateSample()?;
            out.AddBuffer(&out_buf)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(Aac { mft, out, out_buf, fed: 0 })
        }
    }

    /// Koduje 1024 ramki stereo; gotowe ramki AAC trafiają do `sink`.
    pub fn encode(&mut self, pcm: &[[i16; 2]], mut sink: impl FnMut(&[u8])) -> Result<()> {
        debug_assert_eq!(pcm.len(), AAC_FRAME);
        unsafe {
            let len = std::mem::size_of_val(pcm);
            let buf = MFCreateMemoryBuffer(len as u32)?;
            let mut p = std::ptr::null_mut();
            buf.Lock(&mut p, None, None)?;
            std::ptr::copy_nonoverlapping(pcm.as_ptr() as *const u8, p, len);
            buf.Unlock()?;
            buf.SetCurrentLength(len as u32)?;
            let s = MFCreateSample()?;
            s.AddBuffer(&buf)?;
            let at = |n: i64| n * AAC_FRAME as i64 * crate::TICKS_PER_SEC / SAMPLE_RATE as i64;
            s.SetSampleTime(at(self.fed))?;
            s.SetSampleDuration(at(self.fed + 1) - at(self.fed))?;
            self.fed += 1;
            self.mft.ProcessInput(0, &s, 0)?;
            loop {
                self.out_buf.SetCurrentLength(0)?;
                let mut o = [MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: ManuallyDrop::new(Some(self.out.clone())),
                    dwStatus: 0,
                    pEvents: ManuallyDrop::new(None),
                }];
                let mut status = 0;
                let r = self.mft.ProcessOutput(0, &mut o, &mut status);
                let [o] = o;
                drop(ManuallyDrop::into_inner(o.pSample));
                drop(ManuallyDrop::into_inner(o.pEvents));
                match r {
                    Ok(()) => {}
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                    Err(e) => return Err(e).context("AAC: encoding"),
                }
                let (mut p, mut n) = (std::ptr::null_mut(), 0);
                self.out_buf.Lock(&mut p, None, Some(&mut n))?;
                if n > 0 {
                    sink(std::slice::from_raw_parts(p, n as usize));
                }
                self.out_buf.Unlock()?;
            }
        }
    }
}
