//! Obraz H.264, HEVC i AV1: z postaci, w jakiej oddają go kodery, na format używany w MP4 i z powrotem dla dekoderów.
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Codec {
    #[default]
    H264,
    Hevc,
    Av1,
}
impl Codec {
    pub const ALL: [Codec; 3] = [Codec::H264, Codec::Hevc, Codec::Av1];
    pub fn name(self) -> &'static str {
        match self {
            Codec::H264 => "H.264",
            Codec::Hevc => "HEVC",
            Codec::Av1 => "AV1",
        }
    }
}

/// Nagłówki strumienia, w MP4 trzymane raz, w opisie ścieżki.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParamSets {
    pub codec: Codec,
    /// Tylko HEVC.
    pub vps: Vec<u8>,
    /// Dla AV1: całe OBU z nagłówkiem sekwencji.
    pub sps: Vec<u8>,
    pub pps: Vec<u8>,
}

impl ParamSets {
    pub fn new(codec: Codec) -> ParamSets {
        ParamSets { codec, ..Default::default() }
    }
    pub fn complete(&self) -> bool {
        match self.codec {
            Codec::H264 => self.sps.len() >= 4 && !self.pps.is_empty(),
            Codec::Hevc => self.sps.len() >= 15 && !self.pps.is_empty() && !self.vps.is_empty(),
            Codec::Av1 => av1_config(&self.sps).is_some(),
        }
    }
}

/// Iteruje po jednostkach NAL oddzielonych kodem 00 00 01 / 00 00 00 01.
pub fn nals(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut pos = next_start(data, 0).map(|(_, end)| end);
    std::iter::from_fn(move || loop {
        let begin = pos?;
        let (end, next) = match next_start(data, begin) {
            Some((s, e)) => (s, Some(e)),
            None => (data.len(), None),
        };
        pos = next;
        let mut nal = &data[begin..end];
        while let [rest @ .., 0] = nal {
            nal = rest;
        }
        if !nal.is_empty() {
            return Some(nal);
        }
    })
}

fn next_start(d: &[u8], from: usize) -> Option<(usize, usize)> {
    let mut i = from + 2;
    while i < d.len() {
        // Trzeci bajt > 1 wyklucza trzy pozycje naraz, więc przeskakujemy.
        if d[i] > 1 {
            i += 3;
        } else if d[i] == 1 && d[i - 1] == 0 && d[i - 2] == 0 {
            return Some((i - 2, i + 1));
        } else {
            i += 1;
        }
    }
    None
}

pub struct AccessUnit {
    /// Próbka gotowa do MP4. NAL-e mają z przodu 4-bajtową długość i nie ma wśród nich nagłówków.
    pub data: Vec<u8>,
    pub key: bool,
}

/// Zwraca `None`, gdy pakiet nie zawiera obrazu (np. same nagłówki).
pub fn to_sample(stream: &[u8], params: &mut ParamSets) -> Option<AccessUnit> {
    if params.codec == Codec::Av1 {
        return av1_sample(stream, params);
    }
    let hevc = params.codec == Codec::Hevc;
    let mut data = Vec::with_capacity(stream.len() + 16);
    let mut key = false;
    let mut has_slice = false;
    for nal in nals(stream) {
        let (head, skip, slice, idr) = if hevc {
            let t = nal[0] >> 1 & 0x3f;
            (matches!(t, 32..=34).then(|| t - 32), matches!(t, 35..=38), t < 32, matches!(t, 16..=21))
        } else {
            let t = nal[0] & 0x1f;
            (matches!(t, 7 | 8).then(|| t - 6), matches!(t, 9 | 12), matches!(t, 1..=5), t == 5)
        };
        match head {
            Some(0) => set(&mut params.vps, nal),
            Some(1) => set(&mut params.sps, nal),
            Some(_) => set(&mut params.pps, nal),
            None if skip => {}
            None => {
                has_slice |= slice;
                key |= idr;
                data.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                data.extend_from_slice(nal);
            }
        }
    }
    has_slice.then_some(AccessUnit { data, key })
}

/// Odwrotność `to_sample`: strumień dla dekodera. `params` dokłada nagłówki na początek.
pub fn to_stream(sample: &[u8], codec: Codec, params: Option<&ParamSets>) -> Vec<u8> {
    let mut out = Vec::with_capacity(sample.len() + 128);
    if codec == Codec::Av1 {
        // Klatki kluczowe mają nagłówek sekwencji w sobie.
        out.extend_from_slice(&[0x12, 0]);
        out.extend_from_slice(sample);
        return out;
    }
    if let Some(p) = params {
        for n in [&p.vps, &p.sps, &p.pps].into_iter().filter(|n| !n.is_empty()) {
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(n);
        }
    }
    let mut d = sample;
    while let Some((len, rest)) = d.split_first_chunk::<4>() {
        let Some(nal) = rest.get(..u32::from_be_bytes(*len) as usize) else { break };
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(nal);
        d = &rest[nal.len()..];
    }
    out
}

fn set(slot: &mut Vec<u8>, nal: &[u8]) {
    if slot != nal {
        *slot = nal.to_vec();
    }
}

const SEQUENCE: u8 = 1;

/// Jednostki OBU: (typ, bajty nagłówka bez długości, zawartość). Uszkodzona długość kończy iterację.
fn obus(mut d: &[u8]) -> impl Iterator<Item = (u8, &[u8], &[u8])> {
    std::iter::from_fn(move || {
        let h = *d.first()?;
        let n = if h & 4 != 0 { 2 } else { 1 };
        let head = d.get(..n)?;
        let mut rest = &d[n..];
        let mut len = rest.len();
        if h & 2 != 0 {
            let (mut v, mut i) = (0u64, 0);
            loop {
                let b = *rest.get(i)?;
                v |= ((b & 0x7f) as u64) << (7 * i);
                i += 1;
                if b & 0x80 == 0 {
                    break;
                }
                if i == 8 {
                    return None;
                }
            }
            rest = &rest[i..];
            len = usize::try_from(v).ok()?;
        }
        let body = rest.get(..len)?;
        d = &rest[len..];
        Some((h >> 3 & 15, head, body))
    })
}

/// Zapisuje OBU zawsze z długością, bo w MP4 może jej nie mieć najwyżej ostatnie.
fn put_obu(out: &mut Vec<u8>, head: &[u8], body: &[u8]) {
    out.push(head[0] | 2);
    out.extend_from_slice(&head[1..]);
    let mut n = body.len();
    while n > 0x7f {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
    out.extend_from_slice(body);
}

fn av1_sample(stream: &[u8], params: &mut ParamSets) -> Option<AccessUnit> {
    let mut data = Vec::with_capacity(stream.len() + 32);
    let (mut frame, mut header) = (None, false);
    for (t, head, body) in obus(stream) {
        match t {
            // Znacznik czasu, wypełnienie i lista kafelków nie trafiają do MP4.
            2 | 8 | 15 => continue,
            SEQUENCE => {
                let mut o = Vec::new();
                put_obu(&mut o, head, body);
                set(&mut params.sps, &o);
                header = true;
            }
            // Pierwszy nagłówek klatki: show_existing_frame, frame_type (0 = kluczowa), show_frame.
            3 | 6 if frame.is_none() => frame = Some(body.first()? >> 4 == 1),
            _ => {}
        }
        put_obu(&mut data, head, body);
    }
    let key = frame?;
    if key && !header {
        // Od klatki kluczowej musi dać się zacząć, także po wycięciu początku.
        data.splice(0..0, params.sps.iter().copied());
    }
    Some(AccessUnit { data, key })
}

struct Bits<'a>(&'a [u8], usize);
impl Bits<'_> {
    fn take(&mut self, n: usize) -> Option<u32> {
        (0..n).try_fold(0, |v, _| {
            let b = self.0.get(self.1 / 8)? >> (7 - self.1 % 8) & 1;
            self.1 += 1;
            Some(v << 1 | b as u32)
        })
    }
}

/// Cztery bajty av1C: wersja, profil i poziom, format obrazu (4:2:0, 8 bitów).
pub fn av1_config(obu: &[u8]) -> Option<[u8; 4]> {
    let (_, _, body) = obus(obu).find(|o| o.0 == SEQUENCE)?;
    let mut b = Bits(body, 0);
    let profile = b.take(3)?;
    b.take(1)?;
    let (level, mut tier) = if b.take(1)? == 1 {
        (b.take(5)?, 0)
    } else {
        if b.take(1)? == 1 {
            b.take(32)?;
            b.take(32)?;
            if b.take(1)? == 1 {
                let zeros = (0..32).take_while(|_| b.take(1) == Some(0)).count();
                b.take(zeros)?;
            }
            if b.take(1)? == 1 {
                b.take(32)?;
                b.take(15)?;
            }
        }
        b.take(1)?;
        b.take(5)?;
        b.take(12)?;
        (b.take(5)?, 2)
    };
    if tier == 2 {
        tier = if level > 7 { b.take(1)? } else { 0 };
    }
    Some([0x81, (profile << 5 | level) as u8, (tier << 7) as u8 | 0x0c, 0])
}

/// Profil i poziom z SPS HEVC: 12 bajtów, jak w hvcC.
pub fn hevc_profile(sps: &[u8]) -> Option<[u8; 12]> {
    // Bajt 3 po dwóch zerach to tylko zabezpieczenie strumienia.
    let mut raw = Vec::with_capacity(16);
    let mut zeros = 0;
    for &b in sps.iter().take(24) {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        raw.push(b);
    }
    raw.get(3..15)?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_and_converts() {
        let s = [
            0, 0, 0, 1, 9, 0x10, 0, 0, 0, 1, 0x67, 1, 2, 3, 0, 0, 1, 0x68, 5, 0, 0, 1, 0x65, 7, 0, 3, 8,
        ];
        let mut p = ParamSets::default();
        let au = to_sample(&s, &mut p).unwrap();
        assert_eq!(p.sps, [0x67, 1, 2, 3]);
        assert_eq!(p.pps, [0x68, 5]);
        assert!(au.key && p.complete());
        assert_eq!(au.data, [0, 0, 0, 5, 0x65, 7, 0, 3, 8]);
        assert_eq!(to_stream(&au.data, Codec::H264, None), [0, 0, 0, 1, 0x65, 7, 0, 3, 8]);
        assert!(to_stream(&[0, 0, 0, 9, 1], Codec::H264, None).is_empty());
    }

    #[test]
    fn headers_only_and_garbage() {
        let mut p = ParamSets::default();
        assert!(to_sample(&[0, 0, 1, 0x67, 1, 2, 3], &mut p).is_none());
        assert!(to_sample(&[], &mut p).is_none());
        assert!(to_sample(&[1, 2, 3, 4], &mut p).is_none());
    }

    #[test]
    fn hevc_headers() {
        let nal = |t: u8, n: u8| vec![0, 0, 0, 1, t << 1, 1, n, 9];
        let s = [nal(32, 1), nal(33, 2), nal(34, 3), nal(39, 4), nal(20, 5)].concat();
        let mut p = ParamSets::new(Codec::Hevc);
        let au = to_sample(&s, &mut p).unwrap();
        assert!(au.key && p.vps[2] == 1 && p.sps[2] == 2 && p.pps[2] == 3);
        assert_eq!(au.data, [0, 0, 0, 4, 39 << 1, 1, 4, 9, 0, 0, 0, 4, 40, 1, 5, 9]);
        assert!(!to_sample(&nal(1, 1), &mut p).unwrap().key);
        let back = to_stream(&au.data, Codec::Hevc, Some(&p));
        assert_eq!(nals(&back).count(), 5);
        let sps = [0x42, 1, 1, 1, 0x60, 0, 0, 3, 0, 0x90, 0, 0, 3, 0, 0, 3, 0, 0x7b, 0xa0];
        assert_eq!(hevc_profile(&sps).unwrap(), [1, 0x60, 0, 0, 0, 0x90, 0, 0, 0, 0, 0, 0x7b]);
    }

    #[test]
    fn av1_units() {
        let seq = [0x0A, 2, 7, 7];
        let mut p = ParamSets::new(Codec::Av1);
        // Znacznik czasu, sekwencja i klatka kluczowa bez długości.
        let au = to_sample(&[&[0x12, 0][..], &seq, &[0x30, 0x10, 5]].concat(), &mut p).unwrap();
        assert!(au.key);
        assert_eq!(au.data, [0x0A, 2, 7, 7, 0x32, 2, 0x10, 5]);
        // Kluczowa bez nagłówka dostaje go z zapasu, zwykła nie.
        assert_eq!(to_sample(&[0x32, 2, 0x10, 6], &mut p).unwrap().data, [0x0A, 2, 7, 7, 0x32, 2, 0x10, 6]);
        let plain = to_sample(&[0x32, 2, 0x30, 6], &mut p).unwrap();
        assert!(!plain.key && plain.data == [0x32, 2, 0x30, 6]);
        for bad in [&[0x12, 0][..], &[0x32, 200, 1], &[0x32, 0xff, 0xff], &[0x32]] {
            assert!(to_sample(bad, &mut p).is_none());
        }
        let mut long = vec![];
        put_obu(&mut long, &[0x30], &[9; 300]);
        assert_eq!(obus(&long).next().unwrap().2.len(), 300);
    }
}
