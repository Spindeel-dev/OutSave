//! Ikona i opis plików .exe. Wersja pochodzi z Cargo.toml, bo podpis wymaga zgodnych numerów.
use std::{env, fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=assets");
    if env::var("CARGO_CFG_WINDOWS").is_ok() {
        let v = env::var("CARGO_PKG_VERSION").unwrap();
        let icon = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets/outsave.ico");
        for (bin, about) in [("outsave", "OutSave"), ("outsave-streamdeck", "OutSave for Stream Deck")] {
            let dir = Path::new(&env::var("OUT_DIR").unwrap()).to_path_buf();
            let slashes = |p: &Path| p.to_string_lossy().replace('\\', "/");
            let (out, manifest) = (dir.join(format!("{bin}.rc")), dir.join(format!("{bin}.manifest")));
            for (from, to) in [("assets/outsave.rc", &out), ("assets/outsave.manifest", &manifest)] {
                let text = fs::read_to_string(from)
                    .unwrap()
                    .replace("{ICON}", &slashes(&icon))
                    .replace("{MANIFEST}", &slashes(&manifest))
                    .replace("{NUMBERS}", &format!("{},0", v.replace('.', ",")))
                    .replace("{VERSION}", &v)
                    .replace("{ABOUT}", about)
                    .replace("{FILE}", bin);
                fs::write(to, text).unwrap();
            }
            embed_resource::compile_for(out, [bin], embed_resource::NONE).manifest_optional().unwrap();
        }
    }
}
