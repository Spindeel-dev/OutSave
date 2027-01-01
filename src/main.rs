#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    use outsave::win::{app, log, log_init, shell, store_app};
    use windows::Win32::UI::WindowsAndMessaging::MB_ICONERROR;
    log_init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let quiet = args.iter().any(|a| a == "--cicho");
    let r = if args.iter().any(|a| a == "--test") {
        app::self_test(quiet).map(|ok| if !ok { std::process::exit(2) })
    } else if args.iter().any(|a| a == "--okno") {
        window()
    } else if args.iter().any(|a| a == "--zamknij") {
        shell::quit_all();
        Ok(())
    } else if args.iter().any(|a| a == "--sprzataj") {
        // Instalator usuwa OutSave: zabieramy też plik z folderu CS2.
        shell::cs2_setup(false);
        Ok(())
    } else if args.iter().any(|a| a == "--tlo") || (args.is_empty() && store_app::quiet_login()) {
        app::run(false).map(drop)
    } else {
        // Zwykłe uruchomienie: startuje nagrywarkę z oknem, a gdy już działa, tylko otwiera okno.
        app::run(true).and_then(|started| if started { Ok(()) } else { window() })
    };
    if let Err(e) = r {
        log(&format!("ERROR: {e:#}"));
        if !quiet {
            app::message(&format!("{}\n{e:#}", outsave::i18n::t("OutSave can't start:")), MB_ICONERROR);
        }
        std::process::exit(1);
    }
}

#[cfg(windows)]
fn window() -> anyhow::Result<()> {
    if !outsave::win::shell::claim_window() {
        return Ok(());
    }
    outsave::ui::run().map_err(|e| anyhow::anyhow!("app window: {e}"))
}

#[cfg(not(windows))]
fn main() {
    eprintln!("OutSave only runs on Windows 10/11.");
}
