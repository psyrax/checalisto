#![cfg_attr(windows, windows_subsystem = "windows")]

mod admin;
mod app;
mod kiosk;
mod text;
mod updates;

slint::include_modules!();

use app::App;
use slint::ComponentHandle;
use std::{path::PathBuf, time::Duration};

/// Untouched by updates and by removing the program. On Windows it is `C:\ProgramData\Checalisto`, shared by
/// everyone who uses the PC; on macOS and Linux it belongs to the account that runs the app.
fn data_root() -> PathBuf {
    let var = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(dir) = var("CHECALISTO_DATA_DIR") {
        return dir;
    }
    // Falling back to a temporary folder would quietly lose the records, so there is no fallback.
    if cfg!(windows) {
        return var("ProgramData").unwrap_or_else(|| "C:\\ProgramData".into()).join("Checalisto");
    }
    let home = var("HOME").expect("HOME is always set in a user session");
    if cfg!(target_os = "macos") {
        return home.join("Library/Application Support/Checalisto");
    }
    var("XDG_DATA_HOME").filter(|d| d.is_absolute()).unwrap_or_else(|| home.join(".local/share")).join("checalisto")
}

/// Leaves a trace of a crash next to the data; without a console there is nowhere else to look.
fn log_panics(root: PathBuf) {
    std::panic::set_hook(Box::new(move |info| {
        use std::io::Write;
        let when = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(root.join("errores.log")) {
            let _ = writeln!(f, "{when} v{} {info}", env!("CARGO_PKG_VERSION"));
        }
        eprintln!("{info}");
    }));
}

fn main() -> Result<(), slint::PlatformError> {
    let root = data_root();
    log_panics(root.clone());
    let ui = Main::new()?;

    // Two copies at once would confuse people, so the second one just leaves.
    let _ = std::fs::create_dir_all(&root);
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(root.join("abierto.lock"));
    if let Ok(f) = &lock
        && matches!(f.try_lock(), Err(std::fs::TryLockError::WouldBlock))
    {
        return Ok(());
    }

    let app = App::new(&ui, root);
    app.borrow_mut().lock = lock.ok();
    kiosk::connect(&ui, &app);
    admin::connect(&ui, &app);
    updates::connect(&ui, &app);
    app.borrow_mut().start();

    let timer = slint::Timer::default();
    let ticking = app.clone();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(250), move || ticking.borrow_mut().tick());

    if std::env::var_os("CHECALISTO_WINDOWED").is_none() {
        ui.window().set_maximized(true);
        // macOS and X11 ignore the request until the window is on screen.
        if !cfg!(windows) {
            let window = ui.as_weak();
            slint::Timer::single_shot(Duration::from_millis(200), move || {
                if let Some(ui) = window.upgrade().filter(|ui| !ui.window().is_maximized()) {
                    ui.window().set_maximized(true);
                }
            });
        }
    }
    ui.run()
}
