//! State shared by all screens, plus the once-a-second work.

use crate::{AdminUi, KioskUi, Main, Row, Screen, text};
use slint::{ComponentHandle, Global, ModelRc, SharedString, VecModel};
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};
use checalisto_core::{
    Error, Result,
    backup::{DataDir, Opened},
    clock::{ClockGuard, uptime_secs},
    model::Stamp,
    store::{Admin, Store},
};

const ADMIN_IDLE: Duration = Duration::from_secs(300);
const KIOSK_IDLE: Duration = Duration::from_secs(25);
const DONE_OK: Duration = Duration::from_secs(4);
/// Someone must have time to read why their punch was not saved.
const DONE_FAILED: Duration = Duration::from_secs(20);

pub type Shared = Rc<RefCell<App>>;

pub struct App {
    ui: slint::Weak<Main>,
    root: PathBuf,
    pub dir: Option<DataDir>,
    pub store: Option<Store>,
    pub admin: Option<Admin>,
    pub kiosk: crate::kiosk::State,
    pub panel: crate::admin::State,
    pub updates: crate::updates::State,
    /// Held while the app runs, so a second copy knows to leave.
    pub lock: Option<std::fs::File>,
    guard: ClockGuard,
    pub touched: Instant,
    second: i64,
    minute: i64,
    backup_retry: Option<Instant>,
    /// Why the last backup failed, shown until one succeeds.
    pub backup_problem: String,
}

pub fn rows(v: Vec<Row>) -> ModelRc<Row> {
    ModelRc::new(VecModel::from(v))
}

pub fn row(id: i64, tone: &str, cells: impl IntoIterator<Item = String>) -> Row {
    let cells: Vec<SharedString> = cells.into_iter().map(Into::into).collect();
    Row { id: id as i32, tone: tone.into(), dim: false, cells: ModelRc::new(VecModel::from(cells)) }
}

pub fn strings(v: impl IntoIterator<Item = String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(v.into_iter().map(SharedString::from).collect::<Vec<_>>()))
}

impl App {
    pub fn new(ui: &Main, root: PathBuf) -> Shared {
        let app = Rc::new(RefCell::new(App {
            ui: ui.as_weak(),
            root,
            dir: None,
            store: None,
            admin: None,
            kiosk: Default::default(),
            panel: Default::default(),
            updates: Default::default(),
            lock: None,
            guard: ClockGuard::new(Stamp::now().utc, uptime_secs()),
            touched: Instant::now(),
            second: 0,
            minute: 0,
            backup_retry: None,
            backup_problem: String::new(),
        }));
        let on = |f: fn(&mut App) -> Result<()>| {
            let a = app.clone();
            move || a.borrow_mut().form(f)
        };
        ui.on_setup(on(App::setup));
        ui.on_login(on(App::login));
        ui.on_recover(on(App::recover));
        ui.on_forgot(on(|a| {
            a.clear_form();
            a.ui().set_screen(Screen::Forgot);
            Ok(())
        }));
        ui.on_cancel(on(|a| {
            a.show_kiosk();
            Ok(())
        }));
        ui.on_retry(on(|a| {
            a.start();
            Ok(())
        }));
        let a = app.clone();
        // Fires from inside other callbacks too, so it must tolerate a busy App.
        ui.on_touched(move || {
            if let Ok(mut a) = a.try_borrow_mut() {
                a.touched = Instant::now();
            }
        });
        app
    }

    pub fn ui(&self) -> Main {
        self.ui.upgrade().expect("the window outlives the event loop")
    }

    pub fn store(&mut self) -> Result<&mut Store> {
        self.store.as_mut().ok_or_else(|| Error::invalid("Los datos no están abiertos."))
    }

    pub fn dir(&self) -> Result<&DataDir> {
        self.dir.as_ref().ok_or_else(|| Error::invalid("No se pudo abrir la carpeta de datos."))
    }

    /// Runs a form action and shows its error under the form.
    fn form(&mut self, f: impl FnOnce(&mut App) -> Result<()>) {
        self.touched = Instant::now();
        self.ui().set_error("".into());
        if let Err(e) = f(self) {
            self.ui().set_error(e.to_string().into());
        }
    }

    fn clear_form(&self) {
        let ui = self.ui();
        ui.set_error("".into());
        ui.set_password("".into());
        ui.set_password2("".into());
        ui.set_code("".into());
    }

    pub fn start(&mut self) {
        let now = Stamp::now();
        let ui = self.ui();
        (self.store, self.admin) = (None, None);
        self.clear_form();
        let opened = DataDir::new(&self.root).and_then(|d| {
            let o = d.open(now);
            self.dir = Some(d);
            o
        });
        match opened {
            Ok(Opened::FirstRun) => ui.set_screen(Screen::Setup),
            Ok(Opened::Ready(s)) => {
                self.store = Some(s);
                self.after_open(now);
            }
            Ok(Opened::NeedsRecovery(why)) => {
                ui.set_recovery_reason(why.into());
                self.show_backups();
                ui.set_screen(Screen::Recovery);
            }
            Err(e) => {
                ui.set_error(e.to_string().into());
                ui.set_screen(Screen::Fatal);
            }
        }
    }

    fn after_open(&mut self, now: Stamp) {
        self.guard = ClockGuard::new(now.utc, uptime_secs());
        self.minute = 0;
        self.backup_retry = None;
        self.show_kiosk();
    }

    fn setup(&mut self) -> Result<()> {
        let (ui, now) = (self.ui(), Stamp::now());
        if ui.get_password() != ui.get_password2() {
            return Err(Error::invalid("Las contraseñas no son iguales."));
        }
        let path = self.dir()?.db();
        // Reuses the file if a previous attempt was refused (a short password, for example).
        if self.store.is_none() {
            self.store = Some(Store::create(&path)?);
        }
        let code = self.store()?.setup(&ui.get_clinic_name(), &ui.get_user(), &ui.get_password(), now)?;
        let admin = self.store_login(&ui.get_user(), &ui.get_password(), now)?;
        self.show_secret("Guarda este código de recuperación", &code, RECOVERY_HELP);
        // Goes through the reception screen first, which logs everybody out.
        self.after_open(now);
        self.admin = Some(admin);
        self.open_admin();
        Ok(())
    }

    fn store_login(&mut self, user: &str, password: &str, now: Stamp) -> Result<Admin> {
        self.store()?.login(user, password, now)
    }

    fn login(&mut self) -> Result<()> {
        let ui = self.ui();
        let password = ui.get_password();
        ui.set_password("".into());
        self.admin = Some(self.store_login(&ui.get_user(), &password, Stamp::now())?);
        self.open_admin();
        Ok(())
    }

    fn recover(&mut self) -> Result<()> {
        let ui = self.ui();
        if ui.get_password() != ui.get_password2() {
            return Err(Error::invalid("Las contraseñas no son iguales."));
        }
        let code = self.store()?.recover(&ui.get_user(), &ui.get_code(), &ui.get_password(), Stamp::now())?;
        self.show_secret("Tu código de recuperación nuevo", &code, RECOVERY_HELP);
        self.clear_form();
        ui.set_screen(Screen::Login);
        Ok(())
    }

    pub fn show_secret(&self, title: &str, secret: &str, help: &str) {
        let ui = self.ui();
        ui.set_secret_title(title.into());
        ui.set_secret_help(help.into());
        ui.set_secret(secret.into());
    }

    pub fn show_kiosk(&mut self) {
        self.admin = None;
        self.clear_form();
        let ui = self.ui();
        ui.set_user("".into());
        AdminUi::get(&ui).set_message("".into());
        ui.set_screen(Screen::Kiosk);
        self.second = 0;
        self.kiosk_home();
    }

    pub fn ask_admin(&mut self) {
        self.clear_form();
        self.touched = Instant::now();
        self.ui().set_screen(Screen::Login);
    }

    /// Puts a restored store in use.
    pub fn restored(&mut self, store: Store, now: Stamp) {
        self.store = Some(store);
        self.after_open(now);
        self.kiosk_done(true, "Datos restaurados", "El checador ya está usando el respaldo que elegiste.");
    }

    pub fn tick(&mut self) {
        self.poll_updates();
        let now = Stamp::now();
        if now.utc == self.second {
            return;
        }
        self.second = now.utc;
        let ui = self.ui();
        let local = now.local();
        ui.set_time(local.format("%H:%M").to_string().into());
        ui.set_seconds(local.format("%S").to_string().into());
        ui.set_date(text::long_date(local.date()).into());
        self.expire(&ui);
        if self.store.is_none() || ui.get_screen() == Screen::Setup {
            return;
        }

        let jump = self.guard.observe(now.utc, uptime_secs());
        let minute = now.utc / 60;
        let mut saved = Ok(());
        if let (Some(j), Some(s)) = (jump, self.store.as_mut()) {
            saved = s.record_jump(j, now);
        }
        if minute != self.minute {
            self.minute = minute;
            if let Some(s) = self.store.as_mut() {
                saved = saved.and_then(|_| s.heartbeat(now));
            }
            self.hourly_backup(now);
            self.daily_update_check();
            if ui.get_screen() == Screen::Kiosk && KioskUi::get(&ui).get_step() == crate::KioskStep::People {
                self.refresh_people();
            }
        }
        self.warn(&ui, saved.err());
    }

    fn warn(&mut self, ui: &Main, problem: Option<Error>) {
        let k = KioskUi::get(ui);
        let clock = self.store.as_ref().and_then(|s| s.clock_events().ok()).is_some_and(|e| !e.is_empty());
        let msg = match problem {
            Some(e) => format!("Avisa a administración: no se puede guardar. {e}"),
            None if clock => "La hora de la computadora cambió. Puedes marcar; administración lo va a revisar.".into(),
            None => String::new(),
        };
        // Problems are only re-tested once a minute, so keep showing the last one until then.
        if msg.is_empty() && k.get_warning().starts_with("Avisa") && self.second % 60 != 0 {
            return;
        }
        if k.get_warning() != msg.as_str() {
            k.set_warning(msg.into());
        }
    }

    fn expire(&mut self, ui: &Main) {
        let idle = self.touched.elapsed();
        let limit = match ui.get_screen() {
            Screen::Admin | Screen::Login | Screen::Forgot if ui.get_secret().is_empty() => idle_limit(),
            Screen::Kiosk => match KioskUi::get(ui).get_step() {
                crate::KioskStep::People => return,
                crate::KioskStep::Done if self.kiosk.done_ok => DONE_OK,
                crate::KioskStep::Done => DONE_FAILED,
                _ => KIOSK_IDLE,
            },
            _ => return,
        };
        if idle > limit {
            self.show_kiosk();
        }
    }

    /// One backup an hour, plus the copy on the second folder. A failure retries every ten minutes.
    fn hourly_backup(&mut self, now: Stamp) {
        if self.backup_retry.is_some_and(|t| t.elapsed() < Duration::from_secs(600)) {
            return;
        }
        let due = self.dir().and_then(|d| d.backup_due(now)).unwrap_or(true);
        if due || !self.backup_problem.is_empty() {
            self.backup_retry = Some(Instant::now());
            let _ = self.backup_now(now);
        }
    }

    pub fn backup_now(&mut self, now: Stamp) -> Result<()> {
        let done = (|| {
            let (Some(dir), Some(store)) = (&self.dir, &self.store) else {
                return Err(Error::invalid("Los datos no están abiertos."));
            };
            let made = dir.backup(store, now)?;
            dir.copy_to_extra(&made, &store.settings()?.extra_backup_dir)
        })();
        self.backup_problem = done.as_ref().err().map(|e| e.to_string()).unwrap_or_default();
        done
    }
}

fn idle_limit() -> Duration {
    // Lets a test reach the timeout without waiting five minutes.
    std::env::var("CHECALISTO_ADMIN_IDLE").ok().and_then(|v| v.parse().ok()).map_or(ADMIN_IDLE, Duration::from_secs)
}

const RECOVERY_HELP: &str = "Anótalo en papel y guárdalo lejos de esta computadora. Es la única forma de volver a \
    entrar si se olvida la contraseña de administración. No se vuelve a mostrar.";
