//! The reception screen: pick your name, type your PIN, punch.

use crate::{
    Action, KioskStep, KioskUi, Main, Person,
    app::{App, Shared, row, rows},
    text,
};
use chrono::TimeDelta;
use slint::{ComponentHandle, Global, ModelRc, VecModel};
use std::time::Instant;
use checalisto_core::{
    Error, Result,
    model::{Kind, Stamp},
    report::{self, Status, hhmm},
    shifts::Presence,
};

#[derive(Default)]
pub struct State {
    person: i64,
    /// Set once the PIN was right; cleared on the way home.
    verified: bool,
    first_pin: String,
    pub done_ok: bool,
}

pub fn connect(ui: &Main, app: &Shared) {
    let k = ui.global::<KioskUi>();
    let a = app.clone();
    k.on_pick(move |id| a.borrow_mut().kiosk_try(|a| a.pick(id as i64)));
    let a = app.clone();
    k.on_submit_pin(move |pin| a.borrow_mut().kiosk_try(|a| a.pin(&pin)));
    let a = app.clone();
    k.on_act(move |code| a.borrow_mut().act(&code));
    let a = app.clone();
    k.on_change_pin(move || a.borrow_mut().kiosk_step(KioskStep::NewPin));
    let a = app.clone();
    k.on_back(move || a.borrow_mut().kiosk_home());
    let a = app.clone();
    k.on_admin(move || a.borrow_mut().ask_admin());
}

pub fn describe(p: Presence, now: Stamp) -> (String, &'static str) {
    let when = |t: Stamp| {
        if t.date() == now.date() { t.hm() } else { format!("{} {}", text::short_day(t.date()), t.hm()) }
    };
    match p {
        Presence::Away => ("Fuera".into(), "muted"),
        Presence::Working { since } => (format!("Trabajando desde {}", when(since)), "ok"),
        Presence::OnBreak { since } => (format!("En descanso desde {}", when(since)), "warn"),
        Presence::Forgotten { since } => (format!("Faltó salida del {}", text::short_day(since.date())), "bad"),
    }
}

impl App {
    fn kiosk_try(&mut self, f: impl FnOnce(&mut App) -> Result<()>) {
        self.touched = Instant::now();
        let ui = self.ui();
        let k = KioskUi::get(&ui);
        k.set_error("".into());
        if let Err(e) = f(self) {
            k.set_pin("".into());
            k.set_error(e.to_string().into());
        }
    }

    fn kiosk_step(&mut self, step: KioskStep) {
        self.touched = Instant::now();
        let ui = self.ui();
        let k = KioskUi::get(&ui);
        k.set_pin("".into());
        k.set_error("".into());
        k.set_step(step);
    }

    pub fn kiosk_home(&mut self) {
        self.kiosk = State::default();
        self.kiosk_step(KioskStep::People);
        self.refresh_people();
    }

    pub fn refresh_people(&mut self) {
        let (ui, now) = (self.ui(), Stamp::now());
        let Ok(store) = self.store() else { return };
        let list = store.settings().and_then(|cfg| {
            ui.set_clinic(cfg.clinic_name.into());
            store
                .employees(false)?
                .into_iter()
                .map(|e| {
                    let (status, tone) = describe(store.presence(e.id, now)?, now);
                    Ok(Person {
                        id: e.id as i32,
                        initials: text::initials(&e.name).into(),
                        name: e.name.into(),
                        status: status.into(),
                        tone: tone.into(),
                    })
                })
                .collect::<Result<Vec<_>>>()
        });
        match list {
            Ok(v) => KioskUi::get(&ui).set_people(ModelRc::new(VecModel::from(v))),
            Err(e) => self.kiosk_done(false, "No se pudieron leer los datos", &e.to_string()),
        }
    }

    fn pick(&mut self, id: i64) -> Result<()> {
        self.kiosk.person = id;
        let name = self.store()?.employee(id)?.name;
        KioskUi::get(&self.ui()).set_person_name(name.into());
        self.kiosk_step(KioskStep::Pin);
        Ok(())
    }

    fn pin(&mut self, pin: &str) -> Result<()> {
        let (ui, now, id) = (self.ui(), Stamp::now(), self.kiosk.person);
        match KioskUi::get(&ui).get_step() {
            KioskStep::Pin => {
                self.store()?.verify_pin(id, pin, now)?;
                self.kiosk.verified = true;
                if self.store()?.employee(id)?.pin_temporary {
                    self.kiosk_step(KioskStep::NewPin);
                    return Ok(());
                }
                self.show_actions(now)
            }
            KioskStep::NewPin if self.kiosk.verified => {
                checalisto_core::auth::check_pin(pin)?;
                if self.store()?.is_temporary_pin(id, pin)? {
                    return Err(Error::invalid("Elige un PIN distinto al temporal."));
                }
                self.kiosk.first_pin = pin.into();
                self.kiosk_step(KioskStep::RepeatPin);
                Ok(())
            }
            KioskStep::RepeatPin if self.kiosk.verified => {
                if pin != self.kiosk.first_pin {
                    self.kiosk_step(KioskStep::NewPin);
                    return Err(Error::invalid("No coincidieron. Elige tu PIN otra vez."));
                }
                self.store()?.set_own_pin(id, pin, now)?;
                self.show_actions(now)
            }
            _ => Ok(()),
        }
    }

    fn show_actions(&mut self, now: Stamp) -> Result<()> {
        let (ui, id) = (self.ui(), self.kiosk.person);
        let store = self.store()?;
        let presence = store.presence(id, now)?;
        let from = now.date() - TimeDelta::days(14);
        let history = report::build(store, Some(id), from, now.date(), now)?;
        let k = KioskUi::get(&ui);
        let status = match presence {
            Presence::Forgotten { since } => format!(
                "No marcaste tu salida del {}. Avisa a administración para que la corrijan. Hoy puedes marcar normal.",
                text::long_date(since.date())
            ),
            Presence::Away => "¿Empiezas tu jornada?".into(),
            p => format!("{}.", describe(p, now).0),
        };
        k.set_person_status(status.into());
        let action = |&kind: &Kind| {
            let (label, hint, tone) = match kind {
                Kind::In => ("Entrada", "Empiezo a trabajar", "ok"),
                Kind::BreakStart => ("Salgo a descanso", "Comida o pausa; regreso más tarde", "warn"),
                Kind::BreakEnd => ("Regreso de descanso", "Sigo trabajando", "ok"),
                Kind::Out => ("Salida", "Termino por hoy", "ink"),
            };
            Action { code: kind.code().into(), label: label.into(), hint: hint.into(), tone: tone.into() }
        };
        k.set_actions(ModelRc::new(VecModel::from(presence.actions().iter().map(action).collect::<Vec<_>>())));
        let line = |r: &report::ReportRow| {
            let tone = if matches!(r.status, Status::Incomplete | Status::Absent) { "bad" } else { "" };
            let hours = if r.status == Status::Complete { hhmm(r.net_secs) } else { "—".into() };
            row(0, tone, [text::short_day(r.date), text::hm(r.start), text::hm(r.end), hours, r.status.label().into()])
        };
        k.set_history(rows(history.rows.iter().rev().map(line).collect()));
        self.kiosk_step(KioskStep::Actions);
        Ok(())
    }

    fn act(&mut self, code: &str) {
        let (now, id) = (Stamp::now(), self.kiosk.person);
        let Some(kind) = Kind::from_code(code).filter(|_| self.kiosk.verified) else { return };
        let saved = self.store().and_then(|s| {
            s.punch(id, kind, now)?;
            Ok(s.employee(id)?.name)
        });
        match saved {
            Ok(name) => {
                let title = match kind {
                    Kind::In => "Entrada registrada",
                    Kind::BreakStart => "Descanso registrado",
                    Kind::BreakEnd => "Regreso registrado",
                    Kind::Out => "Salida registrada",
                };
                self.kiosk_done(true, title, &format!("{name} · {}", now.local().format("%H:%M")));
            }
            Err(e @ Error::DoublePunch { .. }) => self.kiosk_done(false, "Ya habías marcado", &e.to_string()),
            Err(e) => self.kiosk_done(false, "NO SE REGISTRÓ", &format!("{e} Si se repite, anota tu hora y avisa a administración.")),
        }
    }

    pub fn kiosk_done(&mut self, ok: bool, title: &str, body: &str) {
        let ui = self.ui();
        let k = KioskUi::get(&ui);
        k.set_done_ok(ok);
        k.set_done_title(title.into());
        k.set_done_text(body.into());
        self.kiosk = State { done_ok: ok, ..State::default() };
        self.kiosk_step(KioskStep::Done);
    }
}
