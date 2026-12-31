//! Długi bufor na dysku. Pliki kasują się same, gdy ostatni pakiet z nich wypadnie z bufora,
//! także po awarii programu (system usuwa je przy zamknięciu uchwytu).
use crate::ring::Ring;
use std::{fs::File, io, path::{Path, PathBuf}, sync::{Arc, Mutex}};

/// Do tylu sekund bufor zostaje w całości w RAM.
pub const RAM_SECONDS: u32 = 120;
const SEGMENT: u64 = 64 << 20;

#[derive(Clone)]
pub enum Data {
    Mem(Arc<[u8]>),
    Disk { seg: Arc<File>, at: u64, len: u32 },
}

impl From<Vec<u8>> for Data {
    fn from(v: Vec<u8>) -> Data {
        Data::Mem(v.into())
    }
}
impl From<&[u8]> for Data {
    fn from(v: &[u8]) -> Data {
        Data::Mem(v.into())
    }
}

impl Data {
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        match self {
            Data::Mem(d) => d.len(),
            Data::Disk { len, .. } => *len as usize,
        }
    }

    pub fn write_to(&self, out: &mut impl io::Write, scratch: &mut Vec<u8>) -> io::Result<()> {
        match self {
            Data::Mem(d) => out.write_all(d),
            Data::Disk { seg, at, len } => {
                scratch.resize(*len as usize, 0);
                read_at(seg, scratch, *at)?;
                out.write_all(scratch)
            }
        }
    }
}

#[cfg(windows)]
fn open(p: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    const DELETE_ON_CLOSE: u32 = 0x0400_0000;
    File::options().read(true).write(true).create_new(true).share_mode(7).custom_flags(DELETE_ON_CLOSE).open(p)
}
#[cfg(unix)]
fn open(p: &Path) -> io::Result<File> {
    let f = File::options().read(true).write(true).create_new(true).open(p)?;
    std::fs::remove_file(p)?;
    Ok(f)
}

#[cfg(windows)]
fn read_at(f: &File, mut b: &mut [u8], mut at: u64) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !b.is_empty() {
        match f.seek_read(b, at)? {
            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            n => {
                b = &mut b[n..];
                at += n as u64;
            }
        }
    }
    Ok(())
}
#[cfg(windows)]
fn write_at(f: &File, mut b: &[u8], mut at: u64) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !b.is_empty() {
        match f.seek_write(b, at)? {
            0 => return Err(io::ErrorKind::WriteZero.into()),
            n => {
                b = &b[n..];
                at += n as u64;
            }
        }
    }
    Ok(())
}
#[cfg(unix)]
fn read_at(f: &File, b: &mut [u8], at: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(f, b, at)
}
#[cfg(unix)]
fn write_at(f: &File, b: &[u8], at: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(f, b, at)
}

pub struct Spooler {
    dir: PathBuf,
    seg: Option<(Arc<File>, u64)>,
    seq: u32,
}

impl Spooler {
    pub fn new(dir: PathBuf) -> Spooler {
        Spooler { dir, seg: None, seq: 0 }
    }

    /// Przenosi na dysk pakiety starsze niż kilka sekund. Zapis odbywa się bez blokowania bufora,
    /// więc wolny dysk nie wstrzyma nagrywania.
    pub fn step(&mut self, ring: &Mutex<Ring>) -> io::Result<()> {
        let batches = {
            let r = ring.lock().unwrap();
            if !r.wants_disk() {
                self.seg = None;
                return Ok(());
            }
            r.spool_batches()
        };
        for b in batches {
            let mut joined = Vec::with_capacity(b.data.iter().map(|d| d.len()).sum());
            b.data.iter().for_each(|d| joined.extend_from_slice(d));
            let (seg, mut at) = self.room(joined.len() as u64)?;
            write_at(&seg, &joined, at)?;
            let moved = b
                .data
                .iter()
                .map(|d| {
                    let x = Data::Disk { seg: seg.clone(), at, len: d.len() as u32 };
                    at += d.len() as u64;
                    x
                })
                .collect();
            ring.lock().unwrap().spooled(b.track, b.first, moved);
        }
        Ok(())
    }

    fn room(&mut self, n: u64) -> io::Result<(Arc<File>, u64)> {
        if self.seg.as_ref().is_none_or(|(_, used)| used + n > SEGMENT) {
            std::fs::create_dir_all(&self.dir)?;
            self.seq += 1;
            let f = open(&self.dir.join(format!("{}-{}.bufor", std::process::id(), self.seq)))?;
            self.seg = Some((Arc::new(f), 0));
        }
        let (f, used) = self.seg.as_mut().unwrap();
        let at = *used;
        *used += n;
        Ok((f.clone(), at))
    }
}
