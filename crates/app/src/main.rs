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

/// `C:\ProgramData\Checalisto`: shared by every Windows user and untouched by updates.
fn data_root() -> PathBuf {
    if let Some(dir) = std::env::var_os("CHECALISTO_DATA_DIR") {
        return dir.into();
    }
    let base = std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("Checalisto")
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

    ui.window().set_maximized(std::env::var_os("CHECALISTO_WINDOWED").is_none());
    ui.run()
}
