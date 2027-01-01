//! HEVC i AV1 z prawdziwych koderów: zapis, odczyt i cięcie. Strumienie robi ffmpeg, folder podaje $OUTSAVE_OUT.
use outsave::{codec::{self, Codec, ParamSets}, edit, mp4, ring::{Clip, Packet}, TICKS_PER_SEC};

#[test]
fn real_streams() {
    let Ok(dir) = std::env::var("OUTSAVE_OUT") else { return };
    for (c, name) in [(Codec::Hevc, "hevc"), (Codec::Av1, "av1")] {
        // Kolejne jednostki: 4 bajty długości i dane.
        let raw = std::fs::read(format!("{dir}/{name}.units")).unwrap();
        let mut params = ParamSets::new(c);
        let (mut d, mut video) = (&raw[..], vec![]);
        while let Some((n, rest)) = d.split_first_chunk::<4>() {
            let n = u32::from_be_bytes(*n) as usize;
            if let Some(au) = codec::to_sample(&rest[..n], &mut params) {
                let i = video.len() as i64;
                video.push(Packet { pts: i * TICKS_PER_SEC / 60, key: au.key, data: au.data.into() });
            }
            d = &rest[n..];
        }
        assert!(params.complete() && video.len() == 300 && video[0].key, "{name}: {}", video.len());
        let keys = video.iter().filter(|p| p.key).count();
        assert_eq!(keys, 5, "{name}");
        let clip = Clip { start: 0, video, audio: vec![], params, width: 640, height: 360 };
        let path = std::path::PathBuf::from(format!("{dir}/{name}.mp4"));
        let _ = std::fs::remove_file(&path);
        edit::save(&clip, &[], &path).unwrap();
        let l = edit::load(&path).unwrap();
        assert_eq!(l.clip.params, clip.params);
        let mut again = vec![];
        mp4::write(&mut again, &l.clip, &[], 0).unwrap();
        assert_eq!(again.len() as u64, std::fs::metadata(&path).unwrap().len());
        // Wycinek od środka i strumień dla dekodera.
        let cut = format!("{dir}/{name}-cut.mp4");
        let _ = std::fs::remove_file(&cut);
        edit::save(&l.cut(2.5, 4.0, &[]).unwrap(), &[], cut.as_ref()).unwrap();
        let mut out = vec![];
        for p in &l.clip.video {
            let mut b = vec![];
            p.data.write_to(&mut b, &mut vec![]).unwrap();
            out.extend(codec::to_stream(&b, c, p.key.then_some(&l.clip.params)));
        }
        std::fs::write(format!("{dir}/{name}-back.{}", if c == Codec::Av1 { "obu" } else { "hevc" }), out).unwrap();
    }
}
