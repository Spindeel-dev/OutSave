//! Zrzuty okna bez Windows: cargo run --example podglad -- <strona> x [szer wys]
//! strona: All | Stars | Screens | Trash | nazwa zakładki | watch:plik | edit:plik | share:plik
use outsave::ui::{Open, Page, Tab, Window};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let size = (a.get(3).map_or(1280.0, |v| v.parse().unwrap()), a.get(4).map_or(800.0, |v| v.parse().unwrap()));
    let opt = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default().with_inner_size([size.0, size.1]).with_decorations(false),
        ..Default::default()
    };
    let run = move |c: &eframe::CreationContext| {
        let tabs = [Tab::General, Tab::Recording, Tab::Sound, Tab::Keys, Tab::Storage, Tab::Games, Tab::Apps];
        let tab = tabs.into_iter().find(|t| format!("{t:?}") == a[1]);
        let page = if a[1] == "Trash" { Page::Trash } else if tab.is_some() { Page::Settings } else { Page::Clips };
        let mut w = Window::new(&c.egui_ctx, page);
        w.tab = tab.unwrap_or(Tab::General);
        w.filter(&a[1]);
        w.game = std::env::var("OUTSAVE_GAME").ok().map(|g| (g.clone(), g));
        if let Some((k, p)) = a[1].split_once(':') {
            let p = p.into();
            w.open(&c.egui_ctx, match k { "montage" => Open::Montage(a[1].split(':').skip(1).map(Into::into).collect()), "edit" => Open::Edit(p), "share" => Open::Share(p), _ => Open::Watch(p) });
        }
        w
    };
    eframe::run_native("podglad", opt, Box::new(move |c| Ok(Box::new(run(c))))).unwrap();
}
