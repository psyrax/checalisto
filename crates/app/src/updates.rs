//! The "Versión" page: looking for updates and installing them. The slow work runs on a thread and
//! reports through a channel that the clock tick reads.

use crate::{
    AdminUi, Main,
    app::{App, Shared},
};
use checalisto_core::{Error, Result, model::Stamp};
use checalisto_update::{self as update, Client, Update, semver::Version};
use slint::{ComponentHandle, Global};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering::SeqCst},
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const DAY: Duration = Duration::from_secs(24 * 3600);

/// Stages of an installation. Once it is INSTALLING it is too late to cancel, and the other way around.
const DOWNLOADING: u8 = 0;
const INSTALLING: u8 = 1;
const CANCELLED: u8 = 2;

enum Msg {
    Checked(update::Result<Option<Update>>),
    Progress(f32),
    Installing,
    Finished(update::Result<()>),
}

pub struct State {
    inbox: Option<Receiver<Msg>>,
    stage: Arc<AtomicU8>,
    pub found: Option<Update>,
    last_check: Option<Instant>,
    /// Nobody asked for this check, so its failure is not worth a red message.
    quiet: bool,
    /// Taken at startup: during an update the installer renames the running program.
    exe: Option<PathBuf>,
}

impl Default for State {
    fn default() -> Self {
        State { inbox: None, stage: Default::default(), found: None, last_check: None, quiet: false, exe: std::env::current_exe().ok() }
    }
}

pub fn connect(ui: &Main, app: &Shared) {
    let g = ui.global::<AdminUi>();
    g.set_v_current(VERSION.into());
    let a = app.clone();
    g.on_check_update(move || {
        a.borrow_mut().admin_try(|a| {
            a.check_update(false);
            Ok("".into())
        })
    });
    let a = app.clone();
    g.on_install_update(move || a.borrow_mut().admin_try(|a| a.install_update()));
    let a = app.clone();
    g.on_cancel_update(move || a.borrow_mut().cancel_update());
    let a = app.clone();
    g.on_set_auto(move |on| {
        a.borrow_mut().admin_try(|a| {
            let by = a.who()?;
            a.store()?.set_auto_update_check(on, &by, Stamp::now())?;
            Ok(if on { "Se va a revisar una vez al día." } else { "Ya no se va a revisar por su cuenta." }.into())
        })
    });
}

fn current() -> Version {
    Version::parse(VERSION).expect("Cargo only accepts valid versions")
}

impl App {
    pub fn load_version(&mut self) -> Result<()> {
        let auto = self.store()?.auto_update_check()?;
        AdminUi::get(&self.ui()).set_v_auto(auto);
        Ok(())
    }

    fn worker(&mut self, work: impl FnOnce(&Sender<Msg>) + Send + 'static) {
        let (tx, rx) = channel();
        self.updates.inbox = Some(rx);
        AdminUi::get(&self.ui()).set_v_busy(true);
        std::thread::spawn(move || work(&tx));
    }

    fn check_update(&mut self, quiet: bool) {
        if self.updates.inbox.is_some() {
            return;
        }
        self.updates.last_check = Some(Instant::now());
        self.updates.quiet = quiet;
        if !quiet {
            self.version_status("", false);
        }
        self.worker(|tx| {
            let _ = tx.send(Msg::Checked(Client::github().check(&current())));
        });
    }

    pub fn daily_update_check(&mut self) {
        let due = self.updates.last_check.is_none_or(|t| t.elapsed() > DAY);
        if due && self.updates.found.is_none() && self.store().and_then(|s| s.auto_update_check()).unwrap_or(false) {
            self.check_update(true);
        }
    }

    fn install_update(&mut self) -> Result<String> {
        let (by, now) = (self.who()?, Stamp::now());
        let Some(up) = self.updates.found.clone() else { return Ok("".into()) };
        if self.updates.inbox.is_some() {
            return Ok("".into());
        }
        // Without a fresh backup there is no way back if the new version misbehaves.
        self.store()?.record_update(VERSION, &up.version.to_string(), &by, now)?;
        let (Some(dir), Some(store)) = (&self.dir, &self.store) else {
            return Err(Error::invalid("Los datos no están abiertos."));
        };
        dir.backup(store, now)?;
        self.version_status("", false);
        AdminUi::get(&self.ui()).set_v_progress(0.0);
        self.ui().set_updating(format!("Descargando la versión {}…", up.version).into());
        AdminUi::get(&self.ui()).set_v_cancellable(true);
        let stage = Arc::new(AtomicU8::new(DOWNLOADING));
        self.updates.stage = stage.clone();
        let exe = self.updates.exe.clone().unwrap_or_default();
        self.worker(move |tx| {
            let progress = |p| tx.send(Msg::Progress(p)).is_ok() && stage.load(SeqCst) == DOWNLOADING;
            let done = Client::github().download(&up, progress).and_then(|installer| {
                stage.compare_exchange(DOWNLOADING, INSTALLING, SeqCst, SeqCst).map_err(|_| update::Error::Cancelled)?;
                let _ = tx.send(Msg::Installing);
                update::install(installer, &exe)
            });
            let _ = tx.send(Msg::Finished(done));
        });
        Ok("".into())
    }

    /// Lets go at once, even if the network is stuck; the thread notices on its own and changes nothing.
    fn cancel_update(&mut self) {
        if self.updates.stage.compare_exchange(DOWNLOADING, CANCELLED, SeqCst, SeqCst).is_ok() {
            self.updates.inbox = None;
            AdminUi::get(&self.ui()).set_v_busy(false);
            self.ui().set_updating("".into());
            self.version_status(&update::Error::Cancelled.to_string(), false);
        }
    }

    fn version_status(&self, text: &str, bad: bool) {
        let ui = self.ui();
        let g = AdminUi::get(&ui);
        g.set_v_status(text.into());
        g.set_v_bad(bad);
    }

    pub fn poll_updates(&mut self) {
        let Some(rx) = &self.updates.inbox else { return };
        let msgs: Vec<Msg> = rx.try_iter().collect();
        let ui = self.ui();
        let g = AdminUi::get(&ui);
        if !ui.get_updating().is_empty() {
            self.touched = Instant::now();
        }
        for m in msgs {
            match m {
                Msg::Progress(p) => g.set_v_progress(p),
                Msg::Installing => {
                    g.set_v_progress(1.0);
                    g.set_v_cancellable(false);
                    ui.set_updating("Instalando. Si la computadora pide permiso, acepta.".into());
                }
                Msg::Checked(r) => {
                    self.updates.inbox = None;
                    g.set_v_busy(false);
                    match r {
                        Ok(Some(up)) => {
                            g.set_v_new(up.version.to_string().into());
                            self.version_status(&format!("Hay una versión nueva: {}", up.version), false);
                            self.updates.found = Some(up);
                        }
                        Ok(None) if !self.updates.quiet => self.version_status("Tienes la versión más reciente.", false),
                        Err(e) if !self.updates.quiet => self.version_status(&e.to_string(), true),
                        _ => {}
                    }
                }
                Msg::Finished(r) => {
                    self.updates.inbox = None;
                    g.set_v_busy(false);
                    ui.set_updating("".into());
                    match r.map_err(|e| e.to_string()).and_then(|_| self.relaunch()) {
                        Ok(()) => return,
                        Err(e) => self.version_status(&e, true),
                    }
                }
            }
        }
    }

    /// Opened from here and not by the installer, so the new version does not run as administrator.
    fn relaunch(&mut self) -> std::result::Result<(), String> {
        const BY_HAND: &str = "La versión nueva ya está instalada. Cierra Checalisto y vuelve a abrirlo.";
        let exe = self.updates.exe.clone().ok_or(BY_HAND)?;
        // The new copy leaves at once if it finds this one still holding the data.
        let lock = self.lock.take();
        drop(lock);
        std::process::Command::new(exe).spawn().map_err(|_| BY_HAND)?;
        self.store = None;
        let _ = slint::quit_event_loop();
        Ok(())
    }
}
