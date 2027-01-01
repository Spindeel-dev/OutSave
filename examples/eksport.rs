//! Test eksportu bez okna (tylko Windows): eksport.exe wejście.mp4 folder
#[cfg(windows)]
fn main() {
    use outsave::{edit, export::Plan, win::{sound, transcode}};
    use std::sync::{Arc, Mutex};
    let a: Vec<String> = std::env::args().collect();
    outsave::win::log_init();
    outsave::win::shell::thread_init();
    let l = Arc::new(edit::load(a[1].as_ref()).unwrap());
    println!("{} s, {} fps, {} b/s, stems {:?} {:?}", l.clip.seconds(), l.fps(), l.bitrate(), l.stems(), l.names);
    let n = Mutex::new((0, 0f32));
    sound::peaks(l.clone(), &l.stems(), 100, |_, _, v| { let mut n = n.lock().unwrap(); n.0 += 1; n.1 = n.1.max(v); true });
    println!("fala: {:?}", n.lock().unwrap());
    let w = Plan::whole(&l);
    let mut quiet = w.clone();
    quiet.sound = false;
    for (name, p) in [
        ("kopia", Plan { parts: vec![(2.5, 6.0)], ..w.clone() }),
        ("glosnosc", Plan { parts: vec![(2.5, 6.0)], gains: vec![0.5; w.gains.len()], ..w.clone() }),
        ("pion", Plan { parts: vec![(1.0, 3.0), (5.0, 7.0)], aspect: Some((9, 16)), copy: false, bitrate: 6_000_000, ..quiet.clone() }),
        ("szybko", Plan { speed: 2.0, copy: false, height: 480, fps: 30, bitrate: 3_000_000, ..quiet.clone() }),
        ("dzwiek", Plan { parts: vec![(1.0, 3.0), (5.0, 7.0)], speed: 0.5, copy: false, ..w.clone() }),
    ] {
        let t = std::time::Instant::now();
        let to = format!("{}/{name}.mp4", a[2]);
        let _ = std::fs::remove_file(&to);
        let r = transcode::run(l.clone(), &p, to.as_ref(), &|_| true);
        // Surowe klatki i dźwięk tuż przed koderami, do porównania poza Windows.
        let (cw, ch) = (l.clip.width, l.clip.height);
        let size = p.size(cw, ch);
        let mut f = std::io::BufWriter::new(std::fs::File::create(format!("{}/{name}_{}x{}.nv12", a[2], size.0, size.1)).unwrap());
        use std::io::Write;
        let mut k = 0;
        transcode::frames(&l, &p, p.crop(cw, ch), size, &mut |b, i| { assert_eq!(i, k); k += 1; f.write_all(b)?; Ok(()) }).unwrap();
        let mut f = std::io::BufWriter::new(std::fs::File::create(format!("{}/{name}.pcm", a[2])).unwrap());
        transcode::pcm(&l, &p, &mut |b| { for s in b.iter().flatten() { f.write_all(&s.to_le_bytes())?; } Ok(()) }).unwrap();
        println!("  klatek {k}");
        println!("{name}: plan {:.2} s, {:?}, {:.1} s", p.seconds(), r.map_err(|e| format!("{e:#}")), t.elapsed().as_secs_f32());
    }
}
#[cfg(not(windows))]
fn main() {}
