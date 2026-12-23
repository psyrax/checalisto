//! The administration panel.

use crate::{
    AdminUi, DayRow, Main, Row, Screen,
    app::{App, Shared, row, rows, strings},
    kiosk::describe,
    text,
};
use chrono::{Datelike, NaiveDate, TimeDelta, Timelike};
use slint::{ComponentHandle, Global, Model, ModelRc, VecModel};
use std::{path::PathBuf, time::Instant};
use checalisto_core::{
    Error, Result, backup, export,
    model::*,
    report::{self, Report, Status, hhmm},
    store::{Admin, EmployeeInput},
};

#[derive(Default)]
pub struct State {
    employee: i64,
    /// Same order as the person pickers.
    ids: Vec<i64>,
    monday: NaiveDate,
    punch: Option<Punch>,
    backups: Vec<PathBuf>,
    report: Option<Report>,
    exported_dir: Option<PathBuf>,
}

pub fn connect(ui: &Main, app: &Shared) {
    let g = ui.global::<AdminUi>();
    macro_rules! on {
        ($event:ident, |$a:ident $(, $arg:ident)*| $body:expr) => {{
            let app = app.clone();
            g.$event(move |$($arg),*| app.borrow_mut().admin_try(|$a| $body));
        }};
    }
    on!(on_open_tab, |a, i| a.open_tab(i));
    on!(on_leave, |a| {
        a.show_kiosk();
        Ok("".into())
    });
    on!(on_review_clock, |a| a.review_clock());
    on!(on_pick_employee, |a, id| a.pick_employee(id as i64));
    on!(on_save_employee, |a| a.save_employee());
    on!(on_reset_pin, |a| a.reset_pin());
    on!(on_toggle_active, |a| a.toggle_active());
    on!(on_copy_monday, |a| a.copy_monday());
    on!(on_load_punches, |a| a.load_punches());
    on!(on_move_week, |a, n| {
        a.panel.monday += TimeDelta::days(7 * n as i64);
        a.load_punches()
    });
    on!(on_pick_punch, |a, id| a.pick_punch(id as i64));
    on!(on_add_punch, |a| a.save_punch(false));
    on!(on_change_punch, |a| a.save_punch(true));
    on!(on_void_punch, |a| a.void_punch());
    on!(on_save_note, |a, keep| a.save_note(keep));
    on!(on_range, |a, i| a.range(i));
    on!(on_run_report, |a| a.run_report());
    on!(on_backup_now, |a| {
        let done = a.backup_now(Stamp::now());
        a.show_backups();
        done.map(|_| "Respaldo listo.".into())
    });
    on!(on_clear_extra, |a| a.set_extra(""));
    on!(on_pick_backup, |a, i| {
        AdminUi::get(&a.ui()).set_backup(i);
        Ok("".into())
    });
    on!(on_save_settings, |a| a.save_settings());
    on!(on_change_password, |a| a.change_password());
    on!(on_add_admin, |a| a.add_admin());
    on!(on_pick_admin, |a, i| {
        AdminUi::get(&a.ui()).set_admin(i);
        Ok("".into())
    });
    on!(on_remove_admin, |a| a.remove_admin());

    let a = app.clone();
    g.on_restore(move || a.borrow_mut().restore());

    // File dialogs run while the event loop keeps going, so App must not stay borrowed meanwhile.
    let a = app.clone();
    g.on_export(move |excel| {
        let a = a.clone();
        let Some((name, dir)) = a.borrow_mut().export_target(excel) else { return };
        let kind = if excel { ("Excel", "xlsx") } else { ("CSV", "csv") };
        let mut d = rfd::AsyncFileDialog::new().set_title("Guardar reporte").set_file_name(name).add_filter(kind.0, &[kind.1]);
        if let Some(dir) = dir {
            d = d.set_directory(dir);
        }
        let _ = slint::spawn_local(async move {
            if let Some(f) = d.save_file().await {
                a.borrow_mut().admin_try(|a| a.export_to(f.path().with_extension(kind.1), excel));
            }
        });
    });
    let a = app.clone();
    g.on_pick_extra(move || {
        let a = a.clone();
        let _ = slint::spawn_local(async move {
            let picked = rfd::AsyncFileDialog::new().set_title("Segunda carpeta de respaldo").pick_folder().await;
            if let Some(f) = picked {
                a.borrow_mut().admin_try(|a| a.set_extra(&f.path().to_string_lossy()));
            }
        });
    });
    let a = app.clone();
    g.on_pick_backup_file(move || {
        let a = a.clone();
        let _ = slint::spawn_local(async move {
            let d = rfd::AsyncFileDialog::new().set_title("Elegir respaldo").add_filter("Respaldo del checador", &["db"]);
            if let Some(f) = d.pick_file().await {
                let mut a = a.borrow_mut();
                a.panel.backups.insert(0, f.path().into());
                a.list_backups();
                AdminUi::get(&a.ui()).set_backup(0);
            }
        });
    });
}

fn monday_of(d: NaiveDate) -> NaiveDate {
    d - TimeDelta::days(d.weekday().num_days_from_monday() as i64)
}

fn month_start(d: NaiveDate) -> NaiveDate {
    d.with_day(1).unwrap_or(d)
}

/// The buttons of the report page, in order.
fn period(i: i32, today: NaiveDate) -> (NaiveDate, NaiveDate) {
    let day = TimeDelta::days(1);
    let month = month_start(today);
    let last_month = month_start(month - day);
    let next_month = month_start(month + TimeDelta::days(32));
    let mid = |m: NaiveDate| m + TimeDelta::days(14);
    match i {
        0 => (monday_of(today), monday_of(today) + TimeDelta::days(6)),
        1 => (monday_of(today) - TimeDelta::days(7), monday_of(today) - day),
        2 if today.day() <= 15 => (month, mid(month)),
        2 => (mid(month) + day, next_month - day),
        3 if today.day() <= 15 => (mid(last_month) + day, month - day),
        3 => (month, mid(month)),
        4 => (month, next_month - day),
        _ => (last_month, month - day),
    }
}

fn min_hm(m: i64) -> String {
    format!("{:02}:{:02}", m / 60, m % 60)
}

fn slot_text(s: Option<Slot>) -> String {
    s.map_or_else(|| "Sin horario".into(), |s| format!("{} a {}", min_hm(s.start), min_hm(s.end)))
}

impl App {
    /// Runs an action that needs an administrator; shows its outcome in the bottom bar.
    pub fn admin_try(&mut self, f: impl FnOnce(&mut App) -> Result<String>) {
        self.touched = Instant::now();
        let ui = self.ui();
        // The recovery screen also lists backups, with nobody logged in.
        if self.admin.is_none() && ui.get_screen() != Screen::Recovery {
            return;
        }
        let (msg, bad) = match f(self) {
            Ok(m) => (m, false),
            Err(e) => (e.to_string(), true),
        };
        let g = AdminUi::get(&ui);
        g.set_message_bad(bad);
        g.set_message(msg.into());
    }

    pub fn who(&self) -> Result<Admin> {
        self.admin.clone().ok_or_else(|| Error::invalid("Vuelve a entrar a administración."))
    }

    pub fn open_admin(&mut self) {
        let ui = self.ui();
        let g = AdminUi::get(&ui);
        g.set_user(self.admin.as_ref().map(|a| a.username.clone()).unwrap_or_default().into());
        ui.set_screen(Screen::Admin);
        self.panel = State { monday: monday_of(Stamp::now().date()), ..State::default() };
        g.set_p_person(0);
        g.set_r_person(0);
        let first = if self.store().is_ok_and(|s| s.employees(true).is_ok_and(|e| e.is_empty())) { 1 } else { 0 };
        self.admin_try(|a| a.open_tab(first));
    }

    fn open_tab(&mut self, tab: i32) -> Result<String> {
        let ui = self.ui();
        let g = AdminUi::get(&ui);
        g.set_tab(tab);
        match tab {
            0 => self.load_today()?,
            1 => return self.pick_employee(0),
            2 => {
                self.load_names()?;
                let today = text::dmy(Stamp::now().date());
                g.set_n_date(today.into());
                g.set_n_note("".into());
                return self.load_punches();
            }
            3 => {
                self.load_names()?;
                return self.range(2);
            }
            4 => {
                g.set_b_user(self.who()?.username.into());
                g.set_b_password("".into());
                g.set_extra_dir(self.store()?.settings()?.extra_backup_dir.into());
                self.show_backups();
            }
            5 => self.load_settings()?,
            7 => self.load_version()?,
            _ => {
                let log = self.store()?.audit_log(500)?;
                g.set_log(rows(log.into_iter().map(|e| row(0, "", [e.at.dmy_hm(), e.actor, e.detail])).collect()));
            }
        }
        Ok("".into())
    }

    // ---- today ----

    fn load_today(&mut self) -> Result<()> {
        let (ui, now) = (self.ui(), Stamp::now());
        let g = AdminUi::get(&ui);
        let store = self.store()?;
        let clock = store.clock_events()?;
        let mut alerts: Vec<String> = clock.iter().map(|e| format!("{} — {}", e.at.dmy_hm(), e.detail)).collect();
        let day = report::build(store, None, now.date(), now.date(), now)?;
        let mut out = vec![];
        for e in store.employees(false)? {
            let presence = store.presence(e.id, now)?;
            let mine: Vec<_> = day.rows.iter().filter(|r| r.employee.id == e.id).collect();
            let (mut status, mut tone) = describe(presence, now);
            if let Some(r) = mine.first().filter(|r| matches!(r.status, Status::Absent | Status::Excused)) {
                status = if r.note.is_empty() { r.status.label().into() } else { r.note.clone() };
                tone = if r.status == Status::Absent { "bad" } else { "warn" };
            }
            let start = mine.first().and_then(|r| r.start);
            let end = mine.last().and_then(|r| r.end);
            let late = mine.first().map_or(0, |r| r.late_min);
            let slot = store.slot_on(e.id, now.date())?;
            let tone = if tone == "muted" { "" } else { tone };
            out.push(row(e.id, tone, [e.name, status, text::hm(start), text::hm(end), slot_text(slot), text::minutes(late)]));
        }
        if !self.backup_problem.is_empty() {
            alerts.push(format!("El último respaldo falló: {}", self.backup_problem));
        }
        if let Some(up) = &self.updates.found {
            alerts.push(format!("Hay una versión nueva, la {}. Puedes instalarla desde «Versión».", up.version));
        }
        g.set_today(rows(out));
        g.set_clock_alert(!clock.is_empty());
        g.set_alerts(strings(alerts));
        Ok(())
    }

    fn review_clock(&mut self) -> Result<String> {
        let by = self.who()?;
        self.store()?.review_clock(&by, Stamp::now())?;
        self.load_today()?;
        Ok("Avisos del reloj revisados. Las marcas hechas mientras tanto siguen señaladas en el reporte.".into())
    }

    // ---- employees ----

    fn load_employees(&mut self) -> Result<()> {
        let list = self.store()?.employees(true)?;
        let v = list.into_iter().map(|e| {
            let state = if !e.active { "Baja" } else if e.pin_temporary { "PIN temporal" } else { "Activo" };
            Row { dim: !e.active, ..row(e.id, "", [e.name, e.position, state.into()]) }
        });
        AdminUi::get(&self.ui()).set_employees(rows(v.collect()));
        Ok(())
    }

    fn set_week(&self, week: &Week) {
        let v: Vec<DayRow> = week
            .iter()
            .zip(text::DAYS)
            .map(|(s, name)| DayRow {
                name: name.into(),
                on: s.is_some(),
                start: s.map(|s| min_hm(s.start)).unwrap_or_default().into(),
                end: s.map(|s| min_hm(s.end)).unwrap_or_default().into(),
            })
            .collect();
        AdminUi::get(&self.ui()).set_week(ModelRc::new(VecModel::from(v)));
    }

    fn read_week(&self) -> Result<Week> {
        let mut week: Week = [None; 7];
        for (slot, d) in week.iter_mut().zip(AdminUi::get(&self.ui()).get_week().iter()).filter(|(_, d)| d.on) {
            let min = |s: &str| {
                let t = text::parse_time(s).map_err(|e| Error::invalid(format!("Horario del {}: {e}", d.name)))?;
                Ok::<_, Error>((t.num_seconds_from_midnight() / 60) as i64)
            };
            *slot = Some(Slot { start: min(&d.start)?, end: min(&d.end)? });
        }
        Ok(week)
    }

    fn pick_employee(&mut self, id: i64) -> Result<String> {
        let ui = self.ui();
        let g = AdminUi::get(&ui);
        self.load_employees()?;
        let (e, week) = if id == 0 {
            (Employee { active: true, ..Default::default() }, [None; 7])
        } else {
            let s = self.store()?;
            (s.employee(id)?, s.week_on(id, Stamp::now().date())?)
        };
        self.panel.employee = id;
        g.set_employee(id as i32);
        g.set_employee_active(e.active);
        g.set_e_name(e.name.into());
        g.set_e_position(e.position.into());
        g.set_e_curp(e.curp.into());
        self.set_week(&week);
        Ok("".into())
    }

    fn save_employee(&mut self) -> Result<String> {
        let (ui, now, by) = (self.ui(), Stamp::now(), self.who()?);
        let g = AdminUi::get(&ui);
        let (name, position, curp) = (g.get_e_name(), g.get_e_position(), g.get_e_curp());
        let input = EmployeeInput { name: &name, position: &position, curp: &curp };
        // Read first: a typo in the schedule must not leave the person half saved.
        let week = self.read_week()?;
        if week.iter().flatten().any(|s| s.start == s.end) {
            return Err(Error::invalid("En el horario, la entrada y la salida no pueden ser iguales."));
        }
        let id = self.panel.employee;
        let store = self.store()?;
        if id == 0 {
            let (id, pin) = store.add_employee(&input, &by, now)?;
            if week.iter().any(Option::is_some) {
                store.save_week(id, &week, &by, now)?;
            }
            self.show_pin(&name, &pin);
            self.pick_employee(0)?;
            return Ok(format!("{} ya está de alta.", name.trim()));
        }
        store.update_employee(id, &input, &by, now)?;
        if store.week_on(id, now.date())? != week {
            store.save_week(id, &week, &by, now)?;
        }
        self.pick_employee(id)?;
        Ok("Cambios guardados. El horario nuevo cuenta desde hoy.".into())
    }

    fn show_pin(&self, name: &str, pin: &str) {
        let help = "Dáselo solo a esa persona. La primera vez que lo use, el checador le pedirá elegir su propio PIN.";
        self.show_secret(&format!("PIN temporal de {}", name.trim()), pin, help);
    }

    fn reset_pin(&mut self) -> Result<String> {
        let (by, id) = (self.who()?, self.panel.employee);
        let name = self.store()?.employee(id)?.name;
        let pin = self.store()?.reset_pin(id, &by, Stamp::now())?;
        self.show_pin(&name, &pin);
        self.load_employees()?;
        Ok("".into())
    }

    fn toggle_active(&mut self) -> Result<String> {
        let (by, id) = (self.who()?, self.panel.employee);
        let e = self.store()?.employee(id)?;
        self.store()?.set_active(id, !e.active, &by, Stamp::now())?;
        self.pick_employee(id)?;
        let what = if e.active { "quedó de baja. Sus registros se conservan." } else { "está activa otra vez." };
        Ok(format!("{} {what}", e.name))
    }

    fn copy_monday(&mut self) -> Result<String> {
        let mut week = self.read_week()?;
        let monday = week[0].ok_or_else(|| Error::invalid("Primero marca el lunes y escribe su horario."))?;
        week[1..5].fill(Some(monday));
        self.set_week(&week);
        Ok("".into())
    }

    // ---- punches ----

    fn load_names(&mut self) -> Result<()> {
        let list = self.store()?.employees(true)?;
        let name = |e: &Employee| if e.active { e.name.clone() } else { format!("{} (baja)", e.name) };
        let ui = self.ui();
        let g = AdminUi::get(&ui);
        g.set_names(strings(list.iter().map(name)));
        g.set_report_names(strings(std::iter::once("Todas las personas".to_string()).chain(list.iter().map(name))));
        self.panel.ids = list.iter().map(|e| e.id).collect();
        Ok(())
    }

    fn punch_person(&self) -> Result<i64> {
        let i = AdminUi::get(&self.ui()).get_p_person();
        self.panel.ids.get(i as usize).copied().ok_or_else(|| Error::invalid("Primero da de alta a una persona."))
    }

    fn load_punches(&mut self) -> Result<String> {
        let ui = self.ui();
        let g = AdminUi::get(&ui);
        let (from, to) = (self.panel.monday, self.panel.monday + TimeDelta::days(6));
        g.set_p_week(format!("Del {} al {}", text::dmy(from), text::dmy(to)).into());
        self.pick_punch(0)?;
        let Ok(id) = self.punch_person() else {
            g.set_punches(rows(vec![]));
            return Ok("".into());
        };
        let start = from.and_hms_opt(0, 0, 0).unwrap_or_default().and_utc().timestamp();
        let store = self.store()?;
        let mut out: Vec<(NaiveDate, i64, Row)> = vec![];
        // A day of margin on each side, then filtered by the local date.
        for p in store.punches(id, start - 86400, start + 8 * 86400, true)? {
            let day = p.at.date();
            if !(from..=to).contains(&day) {
                continue;
            }
            let mut notes = vec![];
            if p.voided {
                notes.push("ANULADA".to_string());
            }
            if p.by_admin {
                notes.push(format!("Administración: {}", p.reason));
            }
            if p.clock_suspect {
                notes.push("Reloj en duda".into());
            }
            let label = capital(p.kind.label());
            let r = row(p.id, "", [label, text::short_day(day), p.at.hm(), notes.join(" · ")]);
            out.push((day, p.at.utc, Row { dim: p.voided, ..r }));
        }
        for n in store.notes(id, from, to)? {
            let r = row(-1, "warn", [n.kind, text::short_day(n.date), "".into(), n.note]);
            out.push((n.date, i64::MAX, r));
        }
        out.sort_by_key(|(d, t, _)| (*d, *t));
        g.set_punches(rows(out.into_iter().map(|x| x.2).collect()));
        Ok("".into())
    }

    fn pick_punch(&mut self, id: i64) -> Result<String> {
        let ui = self.ui();
        let g = AdminUi::get(&ui);
        self.panel.punch = None;
        g.set_punch(0);
        g.set_p_reason("".into());
        if id > 0 {
            let person = self.punch_person()?;
            let found = self.store()?.punches(person, 0, i64::MAX, false)?.into_iter().find(|p| p.id == id);
            let p = found.ok_or_else(|| Error::invalid("Esa marca está anulada; ya no se puede cambiar."))?;
            g.set_punch(id as i32);
            g.set_p_kind(Kind::ALL.iter().position(|k| *k == p.kind).unwrap_or(0) as i32);
            g.set_p_date(text::dmy(p.at.date()).into());
            g.set_p_time(p.at.hm().into());
            self.panel.punch = Some(p);
        } else {
            g.set_p_date(text::dmy(Stamp::now().date()).into());
            g.set_p_time("".into());
        }
        Ok("".into())
    }

    fn save_punch(&mut self, change: bool) -> Result<String> {
        let (ui, by, person) = (self.ui(), self.who()?, self.punch_person()?);
        let g = AdminUi::get(&ui);
        let wall = text::parse_date(&g.get_p_date())?.and_time(text::parse_time(&g.get_p_time())?);
        let at = Stamp::from_wall(wall).ok_or_else(|| Error::invalid("Esa hora no existe por el cambio de horario."))?;
        let kind = *Kind::ALL.get(g.get_p_kind() as usize).unwrap_or(&Kind::In);
        let replaces = self.panel.punch.as_ref().filter(|_| change).map(|p| p.id);
        self.store()?.correct_punch(person, replaces, kind, at, &g.get_p_reason(), &by, Stamp::now())?;
        self.panel.monday = monday_of(at.date());
        self.load_punches()?;
        Ok(if change { "Marca corregida. La original quedó anulada." } else { "Marca agregada." }.into())
    }

    fn void_punch(&mut self) -> Result<String> {
        let (ui, by, person) = (self.ui(), self.who()?, self.punch_person()?);
        let id = self.panel.punch.as_ref().map(|p| p.id).ok_or_else(|| Error::invalid("Elige una marca."))?;
        self.store()?.void_punch(person, id, &AdminUi::get(&ui).get_p_reason(), &by, Stamp::now())?;
        self.load_punches()?;
        Ok("Marca anulada.".into())
    }

    fn save_note(&mut self, keep: bool) -> Result<String> {
        let (ui, by) = (self.ui(), self.who()?);
        let g = AdminUi::get(&ui);
        let kind = if keep { NOTE_KINDS.get(g.get_n_kind() as usize).copied().unwrap_or("Otra") } else { "" };
        let date = text::parse_date(&g.get_n_date())?;
        let note = DayNote { employee_id: self.punch_person()?, date, kind: kind.into(), note: g.get_n_note().into() };
        self.store()?.save_note(&note, &by, Stamp::now())?;
        self.panel.monday = monday_of(date);
        self.load_punches()?;
        g.set_n_note("".into());
        Ok(if keep { "Incidencia guardada." } else { "Incidencia quitada." }.into())
    }

    // ---- reports ----

    fn range(&mut self, i: i32) -> Result<String> {
        let (from, to) = period(i, Stamp::now().date());
        let ui = self.ui();
        let g = AdminUi::get(&ui);
        g.set_r_from(text::dmy(from).into());
        g.set_r_to(text::dmy(to).into());
        self.run_report()
    }

    fn run_report(&mut self) -> Result<String> {
        let ui = self.ui();
        let g = AdminUi::get(&ui);
        self.panel.report = None;
        let (from, to) = (text::parse_date(&g.get_r_from())?, text::parse_date(&g.get_r_to())?);
        if to < from {
            return Err(Error::invalid("La fecha «Hasta» debe ser igual o posterior a «Desde»."));
        }
        if (to - from).num_days() > 400 {
            return Err(Error::invalid("Pide como máximo un año a la vez."));
        }
        let person = (g.get_r_person() as usize).checked_sub(1).and_then(|i| self.panel.ids.get(i).copied());
        let r = report::build(self.store()?, person, from, to, Stamp::now())?;
        let count = |n: i64| if n == 0 { "—".to_string() } else { n.to_string() };
        g.set_summary(rows(
            r.summaries
                .iter()
                .map(|s| {
                    let tone = if s.incomplete > 0 { "bad" } else { "" };
                    row(0, tone, [
                        s.employee.name.clone(),
                        count(s.days),
                        hhmm(s.gross_secs),
                        hhmm(s.break_secs),
                        hhmm(s.net_secs),
                        hhmm(s.scheduled_min * 60),
                        count(s.late_count),
                        count(s.absences),
                        count(s.incomplete),
                    ])
                })
                .collect(),
        ));
        g.set_detail(rows(
            r.rows
                .iter()
                .map(|x| {
                    let tone = match x.status {
                        Status::Incomplete | Status::Absent => "bad",
                        Status::Excused => "warn",
                        _ => "",
                    };
                    let done = x.status == Status::Complete;
                    let time = |s: i64| if done { hhmm(s) } else { "—".into() };
                    row(0, tone, [
                        x.employee.name.clone(),
                        text::short_day(x.date),
                        text::hm(x.start),
                        text::hm(x.end),
                        time(x.break_secs),
                        time(x.net_secs),
                        text::minutes(x.late_min),
                        x.status.label().into(),
                        x.remarks(),
                    ])
                })
                .collect(),
        ));
        self.panel.report = Some(r);
        Ok("".into())
    }

    /// File name and folder to suggest, or None if there is no valid report on screen.
    fn export_target(&mut self, excel: bool) -> Option<(String, Option<PathBuf>)> {
        let mut ready = false;
        // Recomputed so the file always matches the dates on screen.
        self.admin_try(|a| {
            let m = a.run_report()?;
            ready = true;
            Ok(m)
        });
        let r = self.panel.report.as_ref().filter(|_| ready)?;
        let ext = if excel { "xlsx" } else { "csv" };
        let docs = std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("Documents")).filter(|p| p.is_dir());
        let name = format!("asistencia {} a {}.{ext}", r.from, r.to);
        Some((name, self.panel.exported_dir.clone().or(docs)))
    }

    fn export_to(&mut self, path: PathBuf, excel: bool) -> Result<String> {
        let by = self.who()?;
        let cfg = self.store()?.settings()?;
        let r = self.panel.report.take().ok_or_else(|| Error::invalid("Vuelve a generar el reporte."))?;
        let done = if excel { export::xlsx(&r, &cfg, Stamp::now(), &path) } else { export::csv(&r, &cfg, &path) };
        let what = format!("Exportó el reporte del {} al {}", text::dmy(r.from), text::dmy(r.to));
        self.panel.report = Some(r);
        done?;
        self.panel.exported_dir = path.parent().map(Into::into);
        self.store()?.log(&by.username, &what, Stamp::now())?;
        Ok(format!("Reporte guardado en {}", path.display()))
    }

    // ---- backups ----

    pub fn show_backups(&mut self) {
        self.panel.backups = self.dir().and_then(|d| d.backups()).unwrap_or_default();
        AdminUi::get(&self.ui()).set_backup(-1);
        self.list_backups();
    }

    fn list_backups(&self) {
        let v = self.panel.backups.iter().enumerate().map(|(i, p)| {
            let label = match backup::taken_at(p) {
                Some(t) => format!("{}{}", text::short_day(t.date()), t.format("/%Y, %H:%M")),
                None => p.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            };
            let kb = std::fs::metadata(p).map_or(0, |m| m.len().div_ceil(1024));
            row(i as i64, "", [label, format!("{kb} KB")])
        });
        AdminUi::get(&self.ui()).set_backups(rows(v.collect()));
    }

    fn set_extra(&mut self, dir: &str) -> Result<String> {
        let by = self.who()?;
        let mut cfg = self.store()?.settings()?;
        cfg.extra_backup_dir = dir.into();
        self.store()?.save_settings(&cfg, &by, Stamp::now())?;
        AdminUi::get(&self.ui()).set_extra_dir(dir.into());
        self.backup_now(Stamp::now())?;
        self.show_backups();
        Ok(if dir.is_empty() { "Ya no se usa una segunda carpeta." } else { "Listo: se copió un respaldo a esa carpeta." }.into())
    }

    fn restore(&mut self) {
        self.touched = Instant::now();
        let (ui, now) = (self.ui(), Stamp::now());
        let g = AdminUi::get(&ui);
        let recovering = ui.get_screen() == Screen::Recovery;
        if self.admin.is_none() && !recovering {
            return;
        }
        let Some(path) = self.panel.backups.get(g.get_backup() as usize).cloned() else { return };
        let (user, password) = (g.get_b_user(), g.get_b_password());
        g.set_b_password("".into());
        // The file cannot be swapped on Windows while it is open.
        self.store = None;
        let done = self.dir().and_then(|d| d.restore(&path, &user, &password, now));
        match done {
            Ok((store, _)) => self.restored(store, now),
            Err(e) if recovering => ui.set_error(e.to_string().into()),
            Err(e) => {
                let (admin, msg) = (self.admin.take(), format!("No se restauró: {e}"));
                self.start();
                if self.store.is_some() {
                    self.admin = admin;
                    ui.set_screen(Screen::Admin);
                    self.admin_try(|a| {
                        a.open_tab(4)?;
                        Err(Error::Invalid(msg))
                    });
                }
            }
        }
    }

    // ---- settings ----

    fn load_settings(&mut self) -> Result<()> {
        let ui = self.ui();
        let g = AdminUi::get(&ui);
        let (cfg, admins) = (self.store()?.settings()?, self.store()?.admins()?);
        g.set_s_clinic(cfg.clinic_name.into());
        g.set_s_employer(cfg.employer_id.into());
        g.set_s_tolerance(cfg.tolerance_min.to_string().into());
        g.set_s_max(cfg.max_shift_hours.to_string().into());
        for set in [AdminUi::set_s_password, AdminUi::set_a_user, AdminUi::set_a_password] {
            set(&g, "".into());
        }
        g.set_admin(-1);
        g.set_admins(rows(admins.into_iter().enumerate().map(|(i, a)| row(i as i64, "", [a])).collect()));
        let path = self.store()?.path().display().to_string();
        g.set_about(format!("Los datos están en {path}").into());
        Ok(())
    }

    fn save_settings(&mut self) -> Result<String> {
        let (ui, by) = (self.ui(), self.who()?);
        let g = AdminUi::get(&ui);
        let num = |s: slint::SharedString| s.trim().parse().map_err(|_| Error::invalid("Escribe solo números en minutos y horas."));
        let cfg = Settings {
            clinic_name: g.get_s_clinic().into(),
            employer_id: g.get_s_employer().into(),
            tolerance_min: num(g.get_s_tolerance())?,
            max_shift_hours: num(g.get_s_max())?,
            extra_backup_dir: self.store()?.settings()?.extra_backup_dir,
        };
        self.store()?.save_settings(&cfg, &by, Stamp::now())?;
        Ok("Ajustes guardados.".into())
    }

    fn change_password(&mut self) -> Result<String> {
        let by = self.who()?;
        let password = AdminUi::get(&self.ui()).get_s_password();
        self.store()?.change_password(&by, &password, Stamp::now())?;
        self.load_settings()?;
        Ok("Tu contraseña cambió.".into())
    }

    fn add_admin(&mut self) -> Result<String> {
        let (ui, by) = (self.ui(), self.who()?);
        let g = AdminUi::get(&ui);
        self.store()?.add_admin(&g.get_a_user(), &g.get_a_password(), &by, Stamp::now())?;
        self.load_settings()?;
        Ok("Administrador agregado.".into())
    }

    fn remove_admin(&mut self) -> Result<String> {
        let by = self.who()?;
        let i = AdminUi::get(&self.ui()).get_admin() as usize;
        let name = self.store()?.admins()?.get(i).cloned().ok_or_else(|| Error::invalid("Elige un usuario."))?;
        if name == by.username {
            return Err(Error::invalid("No puedes quitarte el acceso a ti. Pídeselo a otro administrador."));
        }
        self.store()?.remove_admin(&name, &by, Stamp::now())?;
        self.load_settings()?;
        Ok(format!("{name} ya no puede entrar a administración."))
    }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payroll_periods() {
        let d = |m, d| NaiveDate::from_ymd_opt(2026, m, d).unwrap();
        assert_eq!(period(0, d(3, 5)), (d(3, 2), d(3, 8)));
        assert_eq!(period(1, d(3, 5)), (d(2, 23), d(3, 1)));
        assert_eq!(period(2, d(3, 5)), (d(3, 1), d(3, 15)));
        assert_eq!(period(2, d(2, 16)), (d(2, 16), d(2, 28)));
        assert_eq!(period(3, d(3, 5)), (d(2, 16), d(2, 28)));
        assert_eq!(period(3, d(3, 31)), (d(3, 1), d(3, 15)));
        assert_eq!(period(4, d(12, 31)), (d(12, 1), d(12, 31)));
        assert_eq!(period(5, d(3, 31)), (d(2, 1), d(2, 28)));
    }
}
