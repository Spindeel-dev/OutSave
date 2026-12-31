//! Zamiana strumienia Annex B (tak oddają go kodery) na format używany w MP4.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParamSets {
    pub sps: Vec<u8>,
    pub pps: Vec<u8>,
}

impl ParamSets {
    pub fn complete(&self) -> bool {
        self.sps.len() >= 4 && !self.pps.is_empty()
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
    /// NAL-e z 4-bajtową długością z przodu, bez SPS/PPS/AUD.
    pub data: Vec<u8>,
    pub key: bool,
}

/// Zwraca `None`, gdy pakiet nie zawiera obrazu (np. same nagłówki).
pub fn to_avcc(annexb: &[u8], params: &mut ParamSets) -> Option<AccessUnit> {
    let mut data = Vec::with_capacity(annexb.len() + 16);
    let mut key = false;
    let mut has_slice = false;
    for nal in nals(annexb) {
        match nal[0] & 0x1f {
            7 => set(&mut params.sps, nal),
            8 => set(&mut params.pps, nal),
            9 | 12 => {}
            t => {
                has_slice |= (1..=5).contains(&t);
                key |= t == 5;
                data.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                data.extend_from_slice(nal);
            }
        }
    }
    has_slice.then_some(AccessUnit { data, key })
}

/// Odwrotność `to_avcc`: strumień dla dekodera. `params` dokłada SPS/PPS na początek.
pub fn to_annexb(avcc: &[u8], params: Option<&ParamSets>) -> Vec<u8> {
    let mut out = Vec::with_capacity(avcc.len() + 128);
    if let Some(p) = params {
        for n in [&p.sps, &p.pps] {
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(n);
        }
    }
    let mut d = avcc;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_and_converts() {
        let s = [
            0, 0, 0, 1, 9, 0x10, 0, 0, 0, 1, 0x67, 1, 2, 3, 0, 0, 1, 0x68, 5, 0, 0, 1, 0x65, 7, 0, 3, 8,
        ];
        let mut p = ParamSets::default();
        let au = to_avcc(&s, &mut p).unwrap();
        assert_eq!(p.sps, [0x67, 1, 2, 3]);
        assert_eq!(p.pps, [0x68, 5]);
        assert!(au.key && p.complete());
        assert_eq!(au.data, [0, 0, 0, 5, 0x65, 7, 0, 3, 8]);
        assert_eq!(to_annexb(&au.data, None), [0, 0, 0, 1, 0x65, 7, 0, 3, 8]);
        assert!(to_annexb(&[0, 0, 0, 9, 1], None).is_empty());
    }

    #[test]
    fn headers_only_and_garbage() {
        let mut p = ParamSets::default();
        assert!(to_avcc(&[0, 0, 1, 0x67, 1, 2, 3], &mut p).is_none());
        assert!(to_avcc(&[], &mut p).is_none());
        assert!(to_avcc(&[1, 2, 3, 4], &mut p).is_none());
    }
}
