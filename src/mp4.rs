//! Minimalny muxer MP4: H.264, HEVC albo AV1 + dowolna liczba ścieżek AAC-LC 48 kHz stereo.
//! Nagłówek (moov) ląduje na początku pliku, więc klip od razu się odtwarza po wysłaniu.
use crate::{codec::{self, Codec, ParamSets}, ring::{Clip, Packet}, spool::Data, AAC_FRAME, SAMPLE_RATE, TICKS_PER_SEC};
use std::io::{self, Write};

const VIDEO_SCALE: u32 = 90_000;
const MOVIE_SCALE: u32 = 90_000;
const CHUNK: i64 = TICKS_PER_SEC / 2;

fn bx(out: &mut Vec<u8>, name: &[u8; 4], body: impl FnOnce(&mut Vec<u8>)) {
    let at = out.len();
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(name);
    body(out);
    let len = (out.len() - at) as u32;
    out[at..at + 4].copy_from_slice(&len.to_be_bytes());
}
fn full(out: &mut Vec<u8>, name: &[u8; 4], ver: u8, flags: u32, body: impl FnOnce(&mut Vec<u8>)) {
    bx(out, name, |o| {
        u32b(o, (ver as u32) << 24 | flags);
        body(o)
    });
}
fn u16b(o: &mut Vec<u8>, v: u16) { o.extend_from_slice(&v.to_be_bytes()) }
fn u32b(o: &mut Vec<u8>, v: u32) { o.extend_from_slice(&v.to_be_bytes()) }
fn u64b(o: &mut Vec<u8>, v: u64) { o.extend_from_slice(&v.to_be_bytes()) }
fn zeros(o: &mut Vec<u8>, n: usize) { o.resize(o.len() + n, 0) }
fn matrix(o: &mut Vec<u8>) {
    for v in [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000] {
        u32b(o, v);
    }
}
fn scale(t: i64, to: u32) -> i64 {
    (t as i128 * to as i128 / TICKS_PER_SEC as i128) as i64
}

struct Track<'a> {
    packets: &'a [Packet],
    /// (indeks pierwszej próbki, liczba próbek)
    chunks: Vec<(usize, usize)>,
    offsets: Vec<u64>,
    kind: Kind<'a>,
    name: &'a str,
}
enum Kind<'a> {
    Video { params: &'a ParamSets, w: u32, h: u32 },
    Audio { default: bool },
}

fn chunks(p: &[Packet]) -> Vec<(usize, usize)> {
    let mut v = Vec::new();
    let mut from = 0;
    for i in 1..=p.len() {
        if i == p.len() || (p[i].pts - p[from].pts) >= CHUNK {
            v.push((from, i - from));
            from = i;
        }
    }
    v
}

pub fn write(out: &mut impl Write, clip: &Clip, audio_names: &[&str], created_unix: u64) -> io::Result<u64> {
    if clip.video.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty clip"));
    }
    let t0 = clip.start;
    let mut tracks = vec![Track {
        packets: &clip.video,
        chunks: chunks(&clip.video),
        offsets: vec![],
        kind: Kind::Video { params: &clip.params, w: clip.width, h: clip.height },
        name: "Video",
    }];
    for (i, a) in clip.audio.iter().enumerate().filter(|(_, a)| !a.is_empty()) {
        tracks.push(Track {
            packets: a,
            chunks: chunks(a),
            offsets: vec![],
            kind: Kind::Audio { default: tracks.len() == 1 },
            name: audio_names.get(i).copied().unwrap_or("Audio"),
        });
    }

    // Kolejność w pliku: chunki wszystkich ścieżek przeplecione według czasu.
    let mut order: Vec<(i64, usize, usize)> = tracks
        .iter()
        .enumerate()
        .flat_map(|(t, tr)| tr.chunks.iter().enumerate().map(move |(c, &(f, _))| (tr.packets[f].pts, t, c)))
        .collect();
    order.sort();
    let mut rel = 0u64;
    for tr in &mut tracks {
        tr.offsets = vec![0; tr.chunks.len()];
    }
    for &(_, t, c) in &order {
        tracks[t].offsets[c] = rel;
        let (f, n) = tracks[t].chunks[c];
        rel += tracks[t].packets[f..f + n].iter().map(|p| p.data.len() as u64).sum::<u64>();
    }
    let payload = rel;

    let mut head = Vec::new();
    bx(&mut head, b"ftyp", |o| {
        o.extend_from_slice(b"isom");
        u32b(o, 512);
        o.extend_from_slice(if clip.params.codec == Codec::Av1 { b"isomiso2av01mp41" } else { b"isomiso2avc1mp41" });
    });
    let big = payload > 0xF000_0000;
    let mdat_header = if big { 16 } else { 8 };
    // Rozmiar moov nie zależy od wartości offsetów, więc wystarczy zbudować go dwa razy.
    let probe = moov(&tracks, t0, 0, big, created_unix).len() as u64;
    let base = head.len() as u64 + probe + mdat_header;
    head.extend(moov(&tracks, t0, base, big, created_unix));
    if big {
        u32b(&mut head, 1);
        head.extend_from_slice(b"mdat");
        u64b(&mut head, payload + 16);
    } else {
        u32b(&mut head, payload as u32 + 8);
        head.extend_from_slice(b"mdat");
    }
    debug_assert_eq!(head.len() as u64, base);
    out.write_all(&head)?;
    let mut scratch = Vec::new();
    for &(_, t, c) in &order {
        let (f, n) = tracks[t].chunks[c];
        for p in &tracks[t].packets[f..f + n] {
            p.data.write_to(out, &mut scratch)?;
        }
    }
    out.flush()?;
    Ok(base + payload)
}

/// Początek pliku pisanego na bieżąco: ftyp i mdat z rozmiarem uzupełnianym na końcu.
pub const STREAM_MDAT_AT: u64 = 32;
pub const STREAM_SIZE_AT: u64 = STREAM_MDAT_AT + 8;
pub fn stream_header() -> Vec<u8> {
    let mut h = Vec::new();
    bx(&mut h, b"ftyp", |o| {
        o.extend_from_slice(b"isom");
        u32b(o, 512);
        o.extend_from_slice(b"isomiso2avc1mp41");
    });
    debug_assert_eq!(h.len() as u64, STREAM_MDAT_AT);
    u32b(&mut h, 1);
    h.extend_from_slice(b"mdat");
    u64b(&mut h, 0);
    h
}

/// Spis treści na koniec pliku pisanego na bieżąco. Pakiety muszą być `Data::Disk` z tego pliku.
pub fn stream_footer(clip: &Clip, names: &[&str], created_unix: u64, end: u64) -> Vec<u8> {
    let at = |p: &Packet| if let Data::Disk { at, len, .. } = &p.data { (*at, at + *len as u64) } else { (0, 0) };
    let mut tracks = Vec::new();
    let mut add = |packets, kind, name| {
        let p: &[Packet] = packets;
        let mut t = Track { packets: p, chunks: vec![], offsets: vec![], kind, name };
        let mut from = 0;
        for i in 1..=p.len() {
            if i == p.len() || at(&p[i]).0 != at(&p[i - 1]).1 {
                t.chunks.push((from, i - from));
                t.offsets.push(at(&p[from]).0);
                from = i;
            }
        }
        tracks.push(t);
    };
    add(&clip.video, Kind::Video { params: &clip.params, w: clip.width, h: clip.height }, "Video");
    let mut first = true;
    for (i, a) in clip.audio.iter().enumerate().filter(|(_, a)| !a.is_empty()) {
        add(a, Kind::Audio { default: std::mem::take(&mut first) }, names.get(i).copied().unwrap_or("Audio"));
    }
    moov(&tracks, clip.start, 0, end > 0xF000_0000, created_unix)
}

/// (długość w sekundach, wysokość obrazu). Czyta tylko nagłówki, także gdy są na końcu pliku.
pub fn probe(f: &mut (impl io::Read + io::Seek)) -> Option<(f64, u32)> {
    let mut at = 0u64;
    loop {
        f.seek(io::SeekFrom::Start(at)).ok()?;
        let mut h = [0u8; 16];
        f.read_exact(&mut h).ok()?;
        if &h[4..8] == b"moov" {
            break;
        }
        let n = u32::from_be_bytes(h[..4].try_into().unwrap()) as u64;
        let n = if n == 1 { u64::from_be_bytes(h[8..].try_into().unwrap()) } else { n };
        at = at.checked_add(n.max(8))?;
    }
    f.seek(io::SeekFrom::Start(at)).ok()?;
    let mut b = [0u8; 288];
    f.read_exact(&mut b).ok()?;
    let find = |name: &[u8; 4]| b.windows(4).position(|w| w == name);
    let n = |i: usize| b.get(i..i + 4).map(|x| u32::from_be_bytes(x.try_into().unwrap()));
    let at = find(b"mvhd")?;
    let (scale, len) = (n(at + 16)?, n(at + 20)?);
    let height = find(b"tkhd").and_then(|t| n(t + 84)).unwrap_or(0) >> 16;
    (scale > 0).then(|| (len as f64 / scale as f64, height))
}

fn moov(tracks: &[Track], t0: i64, base: u64, big: bool, created: u64) -> Vec<u8> {
    let date = (created + 2_082_844_800) as u32; // epoka MP4: rok 1904
    let mut o = Vec::new();
    let timings: Vec<Timing> = tracks.iter().map(|t| timing(t, t0)).collect();
    let total = timings.iter().map(|t| t.movie_len).max().unwrap_or(0);
    bx(&mut o, b"moov", |o| {
        full(o, b"mvhd", 0, 0, |o| {
            for v in [date, date, MOVIE_SCALE, total as u32, 0x10000] {
                u32b(o, v);
            }
            u16b(o, 0x100);
            zeros(o, 10);
            matrix(o);
            zeros(o, 24);
            u32b(o, tracks.len() as u32 + 1);
        });
        for (i, (t, tm)) in tracks.iter().zip(&timings).enumerate() {
            trak(o, i as u32 + 1, t, tm, base, big, date);
        }
    });
    o
}

struct Timing {
    scale: u32,
    media_len: u64,
    movie_len: u64,
    /// Przesunięcie początku względem obrazu: >0 ścieżka zaczyna później.
    delay: i64,
    durations: Vec<u32>,
    composition: Vec<i32>,
}

fn timing(t: &Track, t0: i64) -> Timing {
    match t.kind {
        Kind::Video { .. } => {
            let first = t.packets.iter().map(|p| p.pts).min().unwrap_or(t0);
            let pts: Vec<i64> = t.packets.iter().map(|p| scale(p.pts - first, VIDEO_SCALE)).collect();
            let mut dts = pts.clone();
            dts.sort_unstable();
            let mut d: Vec<u32> = dts.windows(2).map(|w| (w[1] - w[0]) as u32).collect();
            d.push(d.last().copied().unwrap_or(VIDEO_SCALE / 60));
            let len: u64 = d.iter().map(|&x| x as u64).sum();
            let delay = first - t0;
            let movie = (len as i64 + scale(delay, MOVIE_SCALE)).max(0) as u64;
            let comp = pts.iter().zip(&dts).map(|(p, d)| (p - d) as i32).collect();
            Timing { scale: VIDEO_SCALE, media_len: len, movie_len: movie, delay, durations: d, composition: comp }
        }
        Kind::Audio { .. } => {
            let len = t.packets.len() as u64 * AAC_FRAME as u64;
            let delay = t.packets[0].pts - t0;
            let movie = len as i64 * MOVIE_SCALE as i64 / SAMPLE_RATE as i64 + scale(delay, MOVIE_SCALE);
            Timing {
                scale: SAMPLE_RATE,
                media_len: len,
                movie_len: movie.max(0) as u64,
                delay,
                durations: vec![AAC_FRAME as u32; t.packets.len()],
                composition: vec![],
            }
        }
    }
}

fn trak(o: &mut Vec<u8>, id: u32, t: &Track, tm: &Timing, base: u64, big: bool, date: u32) {
    let (w, h, enabled) = match t.kind {
        Kind::Video { w, h, .. } => (w, h, true),
        Kind::Audio { default } => (0, 0, default),
    };
    let audio = matches!(t.kind, Kind::Audio { .. });
    bx(o, b"trak", |o| {
        full(o, b"tkhd", 0, if enabled { 3 } else { 2 }, |o| {
            for v in [date, date, id, 0, tm.movie_len as u32, 0, 0] {
                u32b(o, v);
            }
            u16b(o, 0);
            u16b(o, audio as u16); // ścieżki dźwięku to alternatywy, nie grają naraz
            u16b(o, if audio { 0x100 } else { 0 });
            u16b(o, 0);
            matrix(o);
            u32b(o, w << 16);
            u32b(o, h << 16);
        });
        bx(o, b"edts", |o| {
            full(o, b"elst", 0, 0, |o| {
                let gap = scale(tm.delay.max(0), MOVIE_SCALE) as u32;
                let skip = scale((-tm.delay).max(0), tm.scale) as u32;
                u32b(o, if gap > 0 { 2 } else { 1 });
                if gap > 0 {
                    for v in [gap, u32::MAX, 0x10000] {
                        u32b(o, v);
                    }
                }
                for v in [tm.movie_len as u32 - gap.min(tm.movie_len as u32), skip, 0x10000] {
                    u32b(o, v);
                }
            });
        });
        bx(o, b"mdia", |o| {
            full(o, b"mdhd", 0, 0, |o| {
                for v in [date, date, tm.scale, tm.media_len as u32] {
                    u32b(o, v);
                }
                u16b(o, 0x55C4);
                u16b(o, 0);
            });
            full(o, b"hdlr", 0, 0, |o| {
                u32b(o, 0);
                o.extend_from_slice(if audio { b"soun" } else { b"vide" });
                zeros(o, 12);
                o.extend_from_slice(t.name.as_bytes());
                o.push(0);
            });
            bx(o, b"minf", |o| {
                if audio {
                    full(o, b"smhd", 0, 0, |o| u32b(o, 0));
                } else {
                    full(o, b"vmhd", 0, 1, |o| zeros(o, 8));
                }
                bx(o, b"dinf", |o| {
                    full(o, b"dref", 0, 0, |o| {
                        u32b(o, 1);
                        full(o, b"url ", 0, 1, |_| {});
                    });
                });
                bx(o, b"stbl", |o| stbl(o, t, tm, base, big));
            });
        });
    });
}

fn runs<T: PartialEq + Copy>(v: impl IntoIterator<Item = T>) -> Vec<(u32, T)> {
    let mut r: Vec<(u32, T)> = Vec::new();
    for x in v {
        match r.last_mut() {
            Some((n, y)) if *y == x => *n += 1,
            _ => r.push((1, x)),
        }
    }
    r
}

fn stbl(o: &mut Vec<u8>, t: &Track, tm: &Timing, base: u64, big: bool) {
    full(o, b"stsd", 0, 0, |o| {
        u32b(o, 1);
        match t.kind {
            Kind::Video { params, w, h } => picture(o, params, w, h),
            Kind::Audio { .. } => mp4a(o, t),
        }
    });
    let r = runs(tm.durations.iter().copied());
    full(o, b"stts", 0, 0, |o| {
        u32b(o, r.len() as u32);
        for (n, d) in r {
            u32b(o, n);
            u32b(o, d);
        }
    });
    if tm.composition.iter().any(|&c| c != 0) {
        let r = runs(tm.composition.iter().copied());
        full(o, b"ctts", 1, 0, |o| {
            u32b(o, r.len() as u32);
            for (n, d) in r {
                u32b(o, n);
                u32b(o, d as u32);
            }
        });
    }
    if matches!(t.kind, Kind::Video { .. }) {
        let keys: Vec<u32> = (1..).zip(t.packets).filter(|(_, p)| p.key).map(|(i, _)| i).collect();
        full(o, b"stss", 0, 0, |o| {
            u32b(o, keys.len() as u32);
            keys.iter().for_each(|&k| u32b(o, k));
        });
    }
    full(o, b"stsc", 0, 0, |o| {
        let r = runs(t.chunks.iter().map(|c| c.1 as u32));
        u32b(o, r.len() as u32);
        let mut first = 1;
        for (n, samples) in r {
            u32b(o, first);
            u32b(o, samples);
            u32b(o, 1);
            first += n;
        }
    });
    full(o, b"stsz", 0, 0, |o| {
        u32b(o, 0);
        u32b(o, t.packets.len() as u32);
        t.packets.iter().for_each(|p| u32b(o, p.data.len() as u32));
    });
    full(o, if big { b"co64" } else { b"stco" }, 0, 0, |o| {
        u32b(o, t.offsets.len() as u32);
        for &x in &t.offsets {
            if big { u64b(o, base + x) } else { u32b(o, (base + x) as u32) }
        }
    });
}

fn hvcc(o: &mut Vec<u8>, p: &ParamSets) {
    o.push(1);
    o.extend_from_slice(&codec::hevc_profile(&p.sps).unwrap_or_default());
    // Bez wymagań co do podziału, 4:2:0, 8 bitów, jedna warstwa czasowa, długości po 4 bajty.
    o.extend_from_slice(&[0xF0, 0, 0xFC, 0xFC | 1, 0xF8, 0xF8, 0, 0, 0x0F, 3]);
    for (t, n) in [(32, &p.vps), (33, &p.sps), (34, &p.pps)] {
        o.push(0x80 | t);
        u16b(o, 1);
        u16b(o, n.len() as u16);
        o.extend_from_slice(n);
    }
}

fn avcc(o: &mut Vec<u8>, p: &ParamSets) {
    o.extend_from_slice(&[1, p.sps[1], p.sps[2], p.sps[3], 0xFF, 0xE1]);
    u16b(o, p.sps.len() as u16);
    o.extend_from_slice(&p.sps);
    o.push(1);
    u16b(o, p.pps.len() as u16);
    o.extend_from_slice(&p.pps);
    if matches!(p.sps[1], 100 | 110 | 122 | 144) {
        o.extend_from_slice(&[0xFC | 1, 0xF8, 0xF8, 0]); // 4:2:0, 8 bitów
    }
}

fn picture(o: &mut Vec<u8>, p: &ParamSets, w: u32, h: u32) {
    let name = match p.codec {
        Codec::H264 => b"avc1",
        Codec::Hevc => b"hvc1",
        Codec::Av1 => b"av01",
    };
    bx(o, name, |o| {
        zeros(o, 6);
        u16b(o, 1);
        zeros(o, 16);
        u16b(o, w as u16);
        u16b(o, h as u16);
        u32b(o, 0x48_0000);
        u32b(o, 0x48_0000);
        u32b(o, 0);
        u16b(o, 1);
        zeros(o, 32);
        u16b(o, 24);
        u16b(o, 0xFFFF);
        match p.codec {
            Codec::H264 => bx(o, b"avcC", |o| avcc(o, p)),
            Codec::Hevc => bx(o, b"hvcC", |o| hvcc(o, p)),
            Codec::Av1 => bx(o, b"av1C", |o| {
                o.extend_from_slice(&codec::av1_config(&p.sps).unwrap_or([0x81, 0, 0x0C, 0]));
                o.extend_from_slice(&p.sps);
            }),
        }
        bx(o, b"colr", |o| {
            o.extend_from_slice(b"nclx");
            u16b(o, 1);
            u16b(o, 1);
            u16b(o, 1);
            o.push(0);
        });
        bx(o, b"pasp", |o| {
            u32b(o, 1);
            u32b(o, 1);
        });
    });
}

fn mp4a(o: &mut Vec<u8>, t: &Track) {
    let bytes: u64 = t.packets.iter().map(|p| p.data.len() as u64).sum();
    let rate = (bytes * 8 * SAMPLE_RATE as u64 / (t.packets.len() as u64 * AAC_FRAME as u64)) as u32;
    bx(o, b"mp4a", |o| {
        zeros(o, 6);
        u16b(o, 1);
        zeros(o, 8);
        u16b(o, 2);
        u16b(o, 16);
        u32b(o, 0);
        u32b(o, SAMPLE_RATE << 16);
        full(o, b"esds", 0, 0, |o| {
            // ES -> DecoderConfig -> AudioSpecificConfig (AAC-LC, 48 kHz, stereo)
            o.extend_from_slice(&[3, 25, 0, 0, 0, 4, 17, 0x40, 0x15, 0, 0, 0]);
            u32b(o, rate);
            u32b(o, rate);
            o.extend_from_slice(&[5, 2, 0x11, 0x90, 6, 1, 2]);
        });
    });
}
