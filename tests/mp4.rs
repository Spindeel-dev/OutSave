//! Składa klip z prawdziwego strumienia H.264/AAC i zapisuje do $OUTSAVE_OUT.
use outsave::{codec, ring::*, mp4, AAC_FRAME, SAMPLE_RATE, TICKS_PER_SEC};

#[test]
fn mux_real_streams() {
    let Ok(dir) = std::env::var("OUTSAVE_OUT") else { return };
    let h = std::fs::read(format!("{dir}/v.h264")).unwrap();
    let a = std::fs::read(format!("{dir}/a.aac")).unwrap();
    let mut r = Ring::new(10, 2);
    (r.width, r.height) = (1280, 720);
    // Każda klatka zaczyna się od AUD (x264 aud=1).
    let mut cuts: Vec<usize> = h.windows(5).enumerate().filter(|(_, w)| w[..4] == [0, 0, 0, 1] && w[4] == 9).map(|(i, _)| i).collect();
    cuts.push(h.len());
    let base = 123_456_789_000;
    let mut ap = 0;
    let mut k = 0i64;
    for (i, w) in cuts.windows(2).enumerate() {
        let pts = base + i as i64 * TICKS_PER_SEC / 60;
        let au = codec::to_sample(&h[w[0]..w[1]], &mut r.params).unwrap();
        loop {
            let t = base + 50_000 + k * AAC_FRAME as i64 * TICKS_PER_SEC / SAMPLE_RATE as i64;
            if t > pts || ap + 7 > a.len() { break }
            let len = ((a[ap + 3] as usize & 3) << 11) | (a[ap + 4] as usize) << 3 | a[ap + 5] as usize >> 5;
            let hd = if a[ap + 1] & 1 == 1 { 7 } else { 9 };
            let d: outsave::spool::Data = a[ap + hd..ap + len].into();
            for tr in 0..2 { r.push_audio(tr, Packet { pts: t, key: true, data: d.clone() }); }
            ap += len;
            k += 1;
        }
        r.push_video(Packet { pts, key: au.key, data: au.data.into() });
    }
    let c = r.snapshot().unwrap();
    let mut f = std::fs::File::create(format!("{dir}/out.mp4")).unwrap();
    let n = mp4::write(&mut f, &c, &["Miks", "Gra"], 1_798_000_000).unwrap();
    let (d, h) = mp4::probe(&mut std::fs::File::open(format!("{dir}/out.mp4")).unwrap()).unwrap();
    assert!((10.0..11.1).contains(&d) && h == 720, "{d} {h}");
    assert_eq!(n, std::fs::metadata(format!("{dir}/out.mp4")).unwrap().len());

    // Wczytanie i zapis bez zmian daje ten sam plik, a cięcie zaczyna się dokładnie tam, gdzie trzeba.
    let path = std::path::PathBuf::from(format!("{dir}/out.mp4"));
    let l = outsave::edit::load(&path).unwrap();
    assert_eq!(l.names, ["Miks", "Gra"]);
    let mut again = Vec::new();
    mp4::write(&mut again, &l.clip, &["Miks", "Gra"], 1_798_000_000).unwrap();
    assert_eq!(again.len(), std::fs::metadata(&path).unwrap().len() as usize);
    let cut = l.cut(2.5, 6.0, &[0]).unwrap();
    assert!((cut.seconds() - 3.5).abs() < 0.05, "{}", cut.seconds());
    let _ = std::fs::remove_file(format!("{dir}/cut.mp4"));
    outsave::edit::save(&cut, &["Miks"], format!("{dir}/cut.mp4").as_ref()).unwrap();
    // Cięcie już przyciętego pliku.
    let l2 = outsave::edit::load(format!("{dir}/cut.mp4").as_ref()).unwrap();
    let cut2 = l2.cut(1.25, 2.0, &[0]).unwrap();
    let _ = std::fs::remove_file(format!("{dir}/cut2.mp4"));
    outsave::edit::save(&cut2, &["Miks"], format!("{dir}/cut2.mp4").as_ref()).unwrap();
}
