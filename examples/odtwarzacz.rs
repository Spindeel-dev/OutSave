//! Test odtwarzacza bez okna (tylko Windows): odtwarzacz.exe plik.mp4 folder_na_klatki
#[cfg(windows)]
fn main() {
    use outsave::win::player::{filmstrip, Player};
    use std::{io::Write, time::{Duration, Instant}};
    let a: Vec<String> = std::env::args().collect();
    outsave::win::log_init();
    outsave::win::shell::thread_init();
    let ppm = |name: String, i: &eframe::egui::ColorImage| {
        let mut f = std::fs::File::create(format!("{}/{name}.ppm", a[2])).unwrap();
        write!(f, "P6 {} {} 255\n", i.size[0], i.size[1]).unwrap();
        f.write_all(&i.pixels.iter().flat_map(|p| [p.r(), p.g(), p.b()]).collect::<Vec<_>>()).unwrap();
    };
    let mut n = 0;
    filmstrip(a[1].as_ref(), 10.0, 8, |i, img| { n += 1; ppm(format!("pasek{i}"), &img); true });
    println!("pasek: {n}/8");
    let l = std::sync::Arc::new(outsave::edit::load(a[1].as_ref()).expect("load"));
    let mut p = Player::open(l.clone(), l.stems(), || {}).expect("open");
    let run = |p: &mut Player, ms: u64, name: &str| {
        let t = Instant::now();
        let mut k = 0;
        while t.elapsed() < Duration::from_millis(ms) {
            if let Some(i) = p.frame() { k += 1; ppm(name.into(), &i); }
            std::thread::sleep(Duration::from_millis(5));
        }
        println!("{name}: klatek {k}, czas {:.2}, błąd {:?}", p.time(), p.error());
    };
    run(&mut p, 2500, "start");
    p.play();
    run(&mut p, 2000, "gra");
    p.pause();
    p.seek(7.5);
    run(&mut p, 1500, "przewiniete");
    p.seek(1.0);
    p.speed(2.0);
    p.play();
    run(&mut p, 2000, "szybko");
}
#[cfg(not(windows))]
fn main() {}
