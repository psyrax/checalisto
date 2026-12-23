//! The SQLite file: every read and write goes through here.

use crate::{Error, Result, auth, clock::Jump, model::*, shifts};
use chrono::{Datelike, NaiveDate};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, Transaction, TransactionBehavior, params};
use std::path::{Path, PathBuf};

/// "CLIN" — marks the file as ours so a random database is never accepted.
pub const APP_ID: i32 = 0x434C_494E;
/// Each entry upgrades from the version equal to its index. Never edit a released one; append.
const MIGRATIONS: &[&str] = &[include_str!("schema.sql")];
pub const SCHEMA_VERSION: i32 = MIGRATIONS.len() as i32;

const DOUBLE_PUNCH_SECS: i64 = 60;
const MAX_FAILS: i64 = 5;
const LOCK_SECS: i64 = 60;
const LAST_SEEN: &str = "last_seen";

pub struct Store {
    pub(crate) conn: Connection,
    path: PathBuf,
}

/// Proof of a successful administrator login; carries who did it into the audit log.
#[derive(Debug, Clone)]
pub struct Admin {
    pub username: String,
}

#[derive(Debug, Clone)]
pub struct AuditEntry {
    pub at: Stamp,
    pub actor: String,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct ClockEvent {
    pub at: Stamp,
    pub detail: String,
}

pub struct EmployeeInput<'a> {
    pub name: &'a str,
    pub position: &'a str,
    pub curp: &'a str,
}

fn get_stamp(r: &Row, utc: &str, off: &str) -> rusqlite::Result<Stamp> {
    Ok(Stamp { utc: r.get(utc)?, offset_min: r.get(off)? })
}

fn date_str(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

fn get_date(s: &str) -> NaiveDate {
    s.parse().unwrap_or_default()
}

fn audit(tx: &Transaction, now: Stamp, actor: &str, detail: &str) -> Result<()> {
    tx.execute(
        "INSERT INTO audit_log (at_utc, offset_min, actor, detail) VALUES (?,?,?,?)",
        params![now.utc, now.offset_min, actor, detail],
    )?;
    Ok(())
}

fn need_reason(reason: &str) -> Result<&str> {
    let r = reason.trim();
    if r.chars().count() < 3 { Err(Error::invalid("Escribe el motivo del cambio.")) } else { Ok(r) }
}

/// Opens an existing file and proves it is a healthy timeclock database. Returns its schema version.
pub(crate) fn open_checked(path: &Path, flags: OpenFlags) -> Result<(Connection, i32)> {
    let conn = Connection::open_with_flags(path, flags)?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    let app_id: i32 = conn.query_row("PRAGMA application_id", [], |r| r.get(0))?;
    if app_id != APP_ID {
        return Err(Error::Damaged("no es un archivo del checador".into()));
    }
    let version: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version > SCHEMA_VERSION {
        return Err(Error::NewerData);
    }
    let check: String = conn.query_row("PRAGMA integrity_check(1)", [], |r| r.get(0))?;
    if check != "ok" {
        return Err(Error::Damaged(check));
    }
    Ok((conn, version))
}

impl Store {
    /// Creates a new database. Fails if the file already exists.
    pub fn create(path: &Path) -> Result<Self> {
        std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
        let conn = Connection::open(path)?;
        let s = Self::configure(conn, path)?;
        s.conn.execute_batch(&format!("PRAGMA application_id = {APP_ID}"))?;
        s.migrate(0)?;
        Ok(s)
    }

    /// Opens an existing database; `before_upgrade` runs first if its schema is old.
    pub fn open(path: &Path, before_upgrade: impl FnOnce(&Store) -> Result<()>) -> Result<Self> {
        let (conn, version) = open_checked(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        let s = Self::configure(conn, path)?;
        if version < SCHEMA_VERSION {
            before_upgrade(&s)?;
            s.migrate(version)?;
        }
        Ok(s)
    }

    fn configure(conn: Connection, path: &Path) -> Result<Self> {
        // A rollback journal keeps everything in one file; EXTRA makes a confirmed punch survive a power cut.
        conn.execute_batch("PRAGMA journal_mode = DELETE; PRAGMA synchronous = EXTRA; PRAGMA foreign_keys = ON;")?;
        Ok(Store { conn, path: path.into() })
    }

    fn migrate(&self, from: i32) -> Result<()> {
        for v in from..SCHEMA_VERSION {
            let sql = MIGRATIONS[v as usize];
            self.conn.execute_batch(&format!("BEGIN IMMEDIATE; {sql} PRAGMA user_version = {}; COMMIT;", v + 1))?;
        }
        Ok(())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Caps the file size, so tests can meet a full disk.
    #[doc(hidden)]
    pub fn set_page_limit(&self, pages: i64) -> Result<()> {
        Ok(self.conn.query_row(&format!("PRAGMA max_page_count = {pages}"), [], |_| Ok(()))?)
    }

    fn write<T>(&mut self, f: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    // ---- settings ----

    fn get(&self, key: &str) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT value FROM settings WHERE key = ?", [key], |r| r.get(0)).optional()?)
    }

    fn put(tx: &Transaction, key: &str, value: &str) -> Result<()> {
        tx.execute("INSERT INTO settings VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2", [key, value])?;
        Ok(())
    }

    pub fn settings(&self) -> Result<Settings> {
        let num = |k, default: i64| -> Result<i64> { Ok(self.get(k)?.and_then(|v| v.parse().ok()).unwrap_or(default)) };
        Ok(Settings {
            clinic_name: self.get("clinic_name")?.unwrap_or_default(),
            employer_id: self.get("employer_id")?.unwrap_or_default(),
            tolerance_min: num("tolerance_min", 10)?,
            max_shift_hours: num("max_shift_hours", 16)?,
            extra_backup_dir: self.get("extra_backup_dir")?.unwrap_or_default(),
        })
    }

    pub fn save_settings(&mut self, s: &Settings, by: &Admin, now: Stamp) -> Result<()> {
        if s.clinic_name.trim().is_empty() {
            return Err(Error::invalid("Escribe el nombre del consultorio."));
        }
        if !(0..=120).contains(&s.tolerance_min) {
            return Err(Error::invalid("La tolerancia debe ser de 0 a 120 minutos."));
        }
        if !(8..=48).contains(&s.max_shift_hours) {
            return Err(Error::invalid("El turno más largo debe ser de 8 a 48 horas."));
        }
        self.write(|tx| {
            Self::put(tx, "clinic_name", s.clinic_name.trim())?;
            Self::put(tx, "employer_id", s.employer_id.trim())?;
            Self::put(tx, "tolerance_min", &s.tolerance_min.to_string())?;
            Self::put(tx, "max_shift_hours", &s.max_shift_hours.to_string())?;
            Self::put(tx, "extra_backup_dir", s.extra_backup_dir.trim())?;
            audit(
                tx,
                now,
                &by.username,
                &format!(
                    "Guardó ajustes: tolerancia {} min, turno más largo {} h, segunda carpeta de respaldo «{}»",
                    s.tolerance_min, s.max_shift_hours, s.extra_backup_dir
                ),
            )
        })
    }

    /// Whether the app may ask GitHub for new versions once a day. Off until an administrator turns it on.
    pub fn auto_update_check(&self) -> Result<bool> {
        Ok(self.get("auto_update_check")?.as_deref() == Some("1"))
    }

    pub fn set_auto_update_check(&mut self, on: bool, by: &Admin, now: Stamp) -> Result<()> {
        self.write(|tx| {
            Self::put(tx, "auto_update_check", if on { "1" } else { "0" })?;
            let verb = if on { "Encendió" } else { "Apagó" };
            audit(tx, now, &by.username, &format!("{verb} la revisión diaria de actualizaciones"))
        })
    }

    pub fn record_update(&mut self, from: &str, to: &str, by: &Admin, now: Stamp) -> Result<()> {
        self.write(|tx| audit(tx, now, &by.username, &format!("Empezó a actualizar de la versión {from} a la {to}")))
    }

    // ---- administrators ----

    /// First run: names the clinic, creates the first administrator, returns the recovery code (shown once).
    pub fn setup(&mut self, clinic: &str, user: &str, password: &str, now: Stamp) -> Result<String> {
        if self.is_set_up()? {
            return Err(Error::invalid("El checador ya está configurado."));
        }
        let (clinic, user) = (clinic.trim(), user.trim());
        if clinic.is_empty() || user.is_empty() {
            return Err(Error::invalid("Escribe el nombre del consultorio y el usuario."));
        }
        auth::check_password(password)?;
        let (hash, code) = (auth::hash(password)?, auth::random_recovery_code()?);
        let code_hash = auth::hash(&code)?;
        self.write(|tx| {
            Self::put(tx, "clinic_name", clinic)?;
            Self::put(tx, "recovery_hash", &code_hash)?;
            Self::put(tx, LAST_SEEN, &format!("{} {}", now.utc, now.offset_min))?;
            tx.execute("INSERT INTO admins (username, password_hash) VALUES (?, ?)", [user, &hash])?;
            audit(tx, now, user, "Configuró el checador por primera vez")
        })?;
        Ok(code)
    }

    pub fn is_set_up(&self) -> Result<bool> {
        Ok(self.conn.query_row("SELECT EXISTS (SELECT 1 FROM admins)", [], |r| r.get(0))?)
    }

    pub fn admins(&self) -> Result<Vec<String>> {
        let mut q = self.conn.prepare("SELECT username FROM admins WHERE active ORDER BY username")?;
        Ok(q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn login(&mut self, user: &str, password: &str, now: Stamp) -> Result<Admin> {
        let row = self
            .conn
            .query_row(
                "SELECT id, username, password_hash, failed, locked_until FROM admins WHERE username = ? AND active",
                [user.trim()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?;
        let Some((id, username, hash, failed, locked)) = row else { return Err(Error::WrongPassword) };
        let (id, username, hash, failed, locked): (i64, String, String, i64, i64) = (id, username, hash, failed, locked);
        check_lock(locked, now)?;
        let ok = auth::verify(password, &hash);
        self.write(|tx| {
            count_attempt(tx, "admins", id, ok, failed, now)?;
            match (ok, failed + 1 >= MAX_FAILS) {
                (true, _) => audit(tx, now, &username, "Entró a administración"),
                (false, true) => audit(tx, now, &username, "Contraseña equivocada 5 veces; acceso en pausa 1 minuto"),
                _ => Ok(()),
            }
        })?;
        if ok { Ok(Admin { username }) } else { Err(Error::WrongPassword) }
    }

    pub fn add_admin(&mut self, user: &str, password: &str, by: &Admin, now: Stamp) -> Result<()> {
        let user = user.trim();
        if user.is_empty() {
            return Err(Error::invalid("Escribe el nombre de usuario."));
        }
        auth::check_password(password)?;
        if self.admins()?.iter().any(|a| a.eq_ignore_ascii_case(user)) {
            return Err(Error::invalid("Ese administrador ya existe."));
        }
        let hash = auth::hash(password)?;
        self.write(|tx| {
            tx.execute(
                "INSERT INTO admins (username, password_hash) VALUES (?1, ?2)
                 ON CONFLICT (username) DO UPDATE SET password_hash = ?2, active = 1, failed = 0, locked_until = 0",
                [user, &hash],
            )?;
            audit(tx, now, &by.username, &format!("Dio acceso de administrador a {user}"))
        })
    }

    pub fn remove_admin(&mut self, user: &str, by: &Admin, now: Stamp) -> Result<()> {
        if self.admins()?.len() < 2 {
            return Err(Error::invalid("Debe quedar al menos un administrador."));
        }
        self.write(|tx| {
            tx.execute("UPDATE admins SET active = 0 WHERE username = ?", [user])?;
            audit(tx, now, &by.username, &format!("Quitó el acceso de administrador a {user}"))
        })
    }

    pub fn change_password(&mut self, by: &Admin, password: &str, now: Stamp) -> Result<()> {
        auth::check_password(password)?;
        let hash = auth::hash(password)?;
        self.write(|tx| {
            tx.execute("UPDATE admins SET password_hash = ? WHERE username = ?", [&hash, &by.username])?;
            audit(tx, now, &by.username, "Cambió su contraseña")
        })
    }

    /// Resets a password with the recovery code. The code is spent; a new one is returned.
    pub fn recover(&mut self, user: &str, code: &str, password: &str, now: Stamp) -> Result<String> {
        let stored = self.get("recovery_hash")?.unwrap_or_default();
        if !auth::verify(&auth::normalize_recovery_code(code), &stored) {
            return Err(Error::invalid("El código de recuperación no es correcto."));
        }
        let user = user.trim();
        if !self.admins()?.iter().any(|a| a.eq_ignore_ascii_case(user)) {
            return Err(Error::invalid("No existe ese usuario."));
        }
        auth::check_password(password)?;
        let (hash, fresh) = (auth::hash(password)?, auth::random_recovery_code()?);
        let fresh_hash = auth::hash(&fresh)?;
        self.write(|tx| {
            tx.execute(
                "UPDATE admins SET password_hash = ?, failed = 0, locked_until = 0 WHERE username = ?",
                [&hash, user],
            )?;
            Self::put(tx, "recovery_hash", &fresh_hash)?;
            audit(tx, now, user, "Cambió su contraseña con el código de recuperación")
        })?;
        Ok(fresh)
    }

    // ---- employees ----

    pub fn employees(&self, include_inactive: bool) -> Result<Vec<Employee>> {
        let mut q = self.conn.prepare(
            "SELECT * FROM employees WHERE active_to IS NULL OR ? ORDER BY active_to IS NOT NULL, name COLLATE NOCASE",
        )?;
        let rows = q.query_map([include_inactive], |r| {
            let to: Option<String> = r.get("active_to")?;
            Ok(Employee {
                id: r.get("id")?,
                name: r.get("name")?,
                position: r.get("position")?,
                curp: r.get("curp")?,
                pin_temporary: r.get("pin_temporary")?,
                active: to.is_none(),
                active_from: get_date(&r.get::<_, String>("active_from")?),
                active_to: to.as_deref().map(get_date),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn employee(&self, id: i64) -> Result<Employee> {
        self.employees(true)?.into_iter().find(|e| e.id == id).ok_or_else(|| Error::invalid("No existe esa persona."))
    }

    fn check_employee(&self, e: &EmployeeInput, id: Option<i64>) -> Result<(String, String, String)> {
        let name = e.name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() {
            return Err(Error::invalid("Escribe el nombre."));
        }
        let curp = e.curp.trim().to_uppercase();
        if !curp.is_empty() && (curp.len() != 18 || !curp.bytes().all(|b| b.is_ascii_alphanumeric())) {
            return Err(Error::invalid("La CURP debe tener 18 letras y números. También puedes dejarla vacía."));
        }
        let same = |o: &Employee| Some(o.id) != id && o.name.to_lowercase() == name.to_lowercase();
        if self.employees(false)?.iter().any(same) {
            return Err(Error::invalid("Ya hay una persona con ese nombre. Agrega un apellido para distinguirlas."));
        }
        Ok((name, e.position.trim().to_string(), curp))
    }

    /// Returns the new id and the temporary PIN to hand over.
    pub fn add_employee(&mut self, e: &EmployeeInput, by: &Admin, now: Stamp) -> Result<(i64, String)> {
        let (name, position, curp) = self.check_employee(e, None)?;
        let pin = auth::random_pin()?;
        let hash = auth::hash(&pin)?;
        let id = self.write(|tx| {
            tx.execute(
                "INSERT INTO employees (name, position, curp, pin_hash, active_from) VALUES (?,?,?,?,?)",
                params![name, position, curp, hash, date_str(now.date())],
            )?;
            let id = tx.last_insert_rowid();
            audit(tx, now, &by.username, &format!("Dio de alta a {name}"))?;
            Ok(id)
        })?;
        Ok((id, pin))
    }

    pub fn update_employee(&mut self, id: i64, e: &EmployeeInput, by: &Admin, now: Stamp) -> Result<()> {
        let old = self.employee(id)?;
        let (name, position, curp) = self.check_employee(e, Some(id))?;
        self.write(|tx| {
            tx.execute("UPDATE employees SET name=?, position=?, curp=? WHERE id=?", params![name, position, curp, id])?;
            audit(tx, now, &by.username, &format!("Editó los datos de {} (ahora: {name}, {position})", old.name))
        })
    }

    /// Nobody is ever deleted: their punches must outlive them.
    pub fn set_active(&mut self, id: i64, active: bool, by: &Admin, now: Stamp) -> Result<()> {
        let e = self.employee(id)?;
        if active {
            self.check_employee(&EmployeeInput { name: &e.name, position: "", curp: "" }, Some(id))?;
        }
        self.write(|tx| {
            if active {
                tx.execute("UPDATE employees SET active_to = NULL WHERE id = ?", [id])?;
            } else {
                tx.execute("UPDATE employees SET active_to = ? WHERE id = ?", params![date_str(now.date()), id])?;
            }
            let what = if active { "Reactivó a" } else { "Dio de baja a" };
            audit(tx, now, &by.username, &format!("{what} {}", e.name))
        })
    }

    pub fn reset_pin(&mut self, id: i64, by: &Admin, now: Stamp) -> Result<String> {
        let e = self.employee(id)?;
        let pin = auth::random_pin()?;
        let hash = auth::hash(&pin)?;
        self.write(|tx| {
            tx.execute(
                "UPDATE employees SET pin_hash=?, pin_temporary=1, failed=0, locked_until=0 WHERE id=?",
                params![hash, id],
            )?;
            audit(tx, now, &by.username, &format!("Dio un PIN temporal nuevo a {}", e.name))
        })?;
        Ok(pin)
    }

    pub fn verify_pin(&mut self, id: i64, pin: &str, now: Stamp) -> Result<()> {
        let (name, hash, failed, locked): (String, String, i64, i64) = self.conn.query_row(
            "SELECT name, pin_hash, failed, locked_until FROM employees WHERE id = ? AND active_to IS NULL",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        check_lock(locked, now)?;
        let ok = auth::verify(pin, &hash);
        // Skips a disk write on the everyday path.
        if !ok || failed > 0 {
            self.write(|tx| {
                count_attempt(tx, "employees", id, ok, failed, now)?;
                if !ok && failed + 1 >= MAX_FAILS {
                    audit(tx, now, "Checador", &format!("PIN equivocado 5 veces para {name}; en pausa 1 minuto"))?;
                }
                Ok(())
            })?;
        }
        match (ok, MAX_FAILS - failed - 1) {
            (true, _) => Ok(()),
            (false, left) if left <= 0 => Err(Error::Locked { seconds: LOCK_SECS }),
            (false, left) => Err(Error::WrongPin { left }),
        }
    }

    /// Whether a new PIN repeats the temporary one, which administration knows. Not counted as an attempt.
    pub fn is_temporary_pin(&self, id: i64, pin: &str) -> Result<bool> {
        let hash: Option<String> = self
            .conn
            .query_row("SELECT pin_hash FROM employees WHERE id = ? AND pin_temporary", [id], |r| r.get(0))
            .optional()?;
        Ok(hash.is_some_and(|h| auth::verify(pin, &h)))
    }

    /// The employee replaces their PIN; the current one must have been verified just before.
    pub fn set_own_pin(&mut self, id: i64, pin: &str, now: Stamp) -> Result<()> {
        auth::check_pin(pin)?;
        if self.is_temporary_pin(id, pin)? {
            return Err(Error::invalid("Elige un PIN distinto al temporal."));
        }
        let e = self.employee(id)?;
        let hash = auth::hash(pin)?;
        self.write(|tx| {
            tx.execute("UPDATE employees SET pin_hash=?, pin_temporary=0 WHERE id=?", params![hash, id])?;
            audit(tx, now, &e.name, "Eligió su propio PIN")
        })
    }

    // ---- schedules ----

    /// The week in force on `date`.
    pub fn week_on(&self, employee_id: i64, date: NaiveDate) -> Result<Week> {
        let mut week: Week = [None; 7];
        let mut q = self.conn.prepare_cached(
            "SELECT weekday, start_min, end_min FROM schedules WHERE employee_id = ?1 AND valid_from =
             (SELECT max(valid_from) FROM schedules WHERE employee_id = ?1 AND valid_from <= ?2)",
        )?;
        let mut rows = q.query(params![employee_id, date_str(date)])?;
        while let Some(r) = rows.next()? {
            if let (Some(start), Some(end)) = (r.get(1)?, r.get(2)?) {
                week[r.get::<_, i64>(0)? as usize] = Some(Slot { start, end });
            }
        }
        Ok(week)
    }

    pub fn slot_on(&self, employee_id: i64, date: NaiveDate) -> Result<Option<Slot>> {
        Ok(self.week_on(employee_id, date)?[date.weekday().num_days_from_monday() as usize])
    }

    /// Takes effect today; earlier days keep the schedule they had.
    pub fn save_week(&mut self, employee_id: i64, week: &Week, by: &Admin, now: Stamp) -> Result<()> {
        let e = self.employee(employee_id)?;
        if week.iter().flatten().any(|s| s.start == s.end) {
            return Err(Error::invalid("La hora de entrada y la de salida no pueden ser iguales."));
        }
        let hm = |m: i64| format!("{:02}:{:02}", m / 60, m % 60);
        let text: Vec<String> = ["lun", "mar", "mié", "jue", "vie", "sáb", "dom"]
            .iter()
            .zip(week)
            .filter_map(|(d, s)| s.map(|s| format!("{d} {}-{}", hm(s.start), hm(s.end))))
            .collect();
        self.write(|tx| {
            for (day, slot) in week.iter().enumerate() {
                tx.execute(
                    "INSERT OR REPLACE INTO schedules VALUES (?,?,?,?,?)",
                    params![employee_id, date_str(now.date()), day as i64, slot.map(|s| s.start), slot.map(|s| s.end)],
                )?;
            }
            let text = if text.is_empty() { "sin horario".into() } else { text.join(", ") };
            audit(tx, now, &by.username, &format!("Cambió el horario de {}: {text}", e.name))
        })
    }

    // ---- punches ----

    /// Punches between two UTC times, oldest first.
    pub fn punches(&self, employee_id: i64, from: i64, to: i64, include_voided: bool) -> Result<Vec<Punch>> {
        let mut q = self.conn.prepare_cached(
            "SELECT * FROM punches WHERE employee_id = ? AND at_utc BETWEEN ? AND ?
             AND (voided_utc IS NULL OR ?) ORDER BY at_utc, id",
        )?;
        let rows = q.query_map(params![employee_id, from, to, include_voided], |r| {
            Ok(Punch {
                id: r.get("id")?,
                employee_id: r.get("employee_id")?,
                kind: Kind::from_code(&r.get::<_, String>("kind")?).unwrap_or(Kind::In),
                at: get_stamp(r, "at_utc", "offset_min")?,
                by_admin: r.get::<_, Option<String>>("by_admin")?.is_some(),
                clock_suspect: r.get("clock_suspect")?,
                reason: r.get("reason")?,
                voided: r.get::<_, Option<i64>>("voided_utc")?.is_some(),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Recent valid punches in the order that reflects what the person did last.
    fn recent(&self, employee_id: i64, now: Stamp) -> Result<Vec<Punch>> {
        let mut p = self.punches(employee_id, now.utc - 7 * 86400, i64::MAX, false)?;
        if p.last().is_some_and(|l| l.at.utc > now.utc + crate::clock::TOLERANCE_SECS) {
            // The clock went back: times no longer tell the order, but the ids still do.
            p.sort_by_key(|p| p.id);
        }
        Ok(p)
    }

    pub fn presence(&self, employee_id: i64, now: Stamp) -> Result<shifts::Presence> {
        let max = self.settings()?.max_shift_hours;
        Ok(shifts::presence(&self.recent(employee_id, now)?, now, max))
    }

    /// Records a punch from the reception screen. Returning Ok means it is on disk.
    pub fn punch(&mut self, employee_id: i64, kind: Kind, now: Stamp) -> Result<()> {
        if let Some(last) = self.recent(employee_id, now)?.iter().filter(|p| !p.by_admin).max_by_key(|p| p.id)
            && (last.at.utc - now.utc).abs() < DOUBLE_PUNCH_SECS
        {
            return Err(Error::DoublePunch { kind: last.kind.label(), at: last.at.hm() });
        }
        if !self.presence(employee_id, now)?.actions().contains(&kind) {
            return Err(Error::WrongAction);
        }
        let suspect = !self.clock_events()?.is_empty();
        self.write(|tx| {
            tx.execute(
                "INSERT INTO punches (employee_id, kind, at_utc, offset_min, recorded_utc, clock_suspect)
                 VALUES (?,?,?,?,?,?)",
                params![employee_id, kind.code(), now.utc, now.offset_min, now.utc, suspect],
            )?;
            Ok(())
        })
    }

    /// Adds a punch, or replaces `replaces` with a corrected one. The original stays, voided and linked.
    #[allow(clippy::too_many_arguments)]
    pub fn correct_punch(
        &mut self,
        employee_id: i64,
        replaces: Option<i64>,
        kind: Kind,
        at: Stamp,
        reason: &str,
        by: &Admin,
        now: Stamp,
    ) -> Result<()> {
        let reason = need_reason(reason)?;
        let e = self.employee(employee_id)?;
        if at.utc > now.utc {
            return Err(Error::invalid("No se puede registrar una marca en el futuro."));
        }
        self.write(|tx| {
            let before = match replaces {
                Some(id) => format!(" en lugar de {}", void(tx, id, employee_id, by, now)?),
                None => String::new(),
            };
            tx.execute(
                "INSERT INTO punches (employee_id, kind, at_utc, offset_min, recorded_utc, by_admin, reason, replaces)
                 VALUES (?,?,?,?,?,?,?,?)",
                params![employee_id, kind.code(), at.utc, at.offset_min, now.utc, by.username, reason, replaces],
            )?;
            let what = format!("{}: puso {} {}{before}. Motivo: {reason}", e.name, kind.label(), at.dmy_hm());
            audit(tx, now, &by.username, &what)
        })
    }

    pub fn void_punch(&mut self, employee_id: i64, id: i64, reason: &str, by: &Admin, now: Stamp) -> Result<()> {
        let reason = need_reason(reason)?;
        let e = self.employee(employee_id)?;
        self.write(|tx| {
            let was = void(tx, id, employee_id, by, now)?;
            audit(tx, now, &by.username, &format!("{}: anuló {was}. Motivo: {reason}", e.name))
        })
    }

    // ---- day notes ----

    /// An empty `kind` removes the note.
    pub fn save_note(&mut self, n: &DayNote, by: &Admin, now: Stamp) -> Result<()> {
        let e = self.employee(n.employee_id)?;
        let day = n.date.format("%d/%m/%Y");
        self.write(|tx| {
            if n.kind.is_empty() {
                tx.execute(
                    "DELETE FROM day_notes WHERE employee_id = ? AND date = ?",
                    params![n.employee_id, date_str(n.date)],
                )?;
                return audit(tx, now, &by.username, &format!("{}: quitó la incidencia del {day}", e.name));
            }
            tx.execute(
                "INSERT OR REPLACE INTO day_notes VALUES (?,?,?,?)",
                params![n.employee_id, date_str(n.date), n.kind, n.note.trim()],
            )?;
            audit(tx, now, &by.username, &format!("{}: incidencia del {day}: {} {}", e.name, n.kind, n.note.trim()))
        })
    }

    pub fn notes(&self, employee_id: i64, from: NaiveDate, to: NaiveDate) -> Result<Vec<DayNote>> {
        let mut q = self.conn.prepare_cached(
            "SELECT date, kind, note FROM day_notes WHERE employee_id = ? AND date BETWEEN ? AND ? ORDER BY date",
        )?;
        let rows = q.query_map(params![employee_id, date_str(from), date_str(to)], |r| {
            Ok(DayNote { employee_id, date: get_date(&r.get::<_, String>(0)?), kind: r.get(1)?, note: r.get(2)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ---- clock ----

    /// Call on start and every minute. Records a problem if time went backwards since the last call.
    pub fn heartbeat(&mut self, now: Stamp) -> Result<()> {
        let last = self.get(LAST_SEEN)?.and_then(|v| {
            let (utc, off) = v.split_once(' ')?;
            Some(Stamp { utc: utc.parse().ok()?, offset_min: off.parse().ok()? })
        });
        let detail = last.and_then(|l| {
            if now.utc < l.utc - crate::clock::TOLERANCE_SECS {
                Some(format!("El reloj de la computadora se atrasó: ya había marcado {}", l.dmy_hm()))
            } else if now.offset_min != l.offset_min {
                let h = |m: i32| format!("UTC{:+.1}", m as f64 / 60.0);
                Some(format!("Cambió la zona horaria de la computadora: de {} a {}", h(l.offset_min), h(now.offset_min)))
            } else {
                None
            }
        });
        self.write(|tx| {
            if let Some(d) = &detail {
                clock_event(tx, now, d)?;
            }
            Self::put(tx, LAST_SEEN, &format!("{} {}", now.utc, now.offset_min))
        })
    }

    pub fn record_jump(&mut self, jump: Jump, now: Stamp) -> Result<()> {
        let way = if jump.seconds > 0 { "adelantó" } else { "atrasó" };
        let detail = format!("El reloj de la computadora se {way} {} min con el checador abierto", jump.seconds.abs() / 60);
        self.write(|tx| {
            clock_event(tx, now, &detail)?;
            // Already recorded here, so the next heartbeat must not report it again.
            Self::put(tx, LAST_SEEN, &format!("{} {}", now.utc, now.offset_min))
        })
    }

    /// Clock problems nobody has reviewed yet.
    pub fn clock_events(&self) -> Result<Vec<ClockEvent>> {
        let mut q = self.conn.prepare_cached("SELECT * FROM clock_events WHERE reviewed_by IS NULL ORDER BY id")?;
        let rows = q.query_map([], |r| {
            Ok(ClockEvent { at: get_stamp(r, "at_utc", "offset_min")?, detail: r.get("detail")? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn review_clock(&mut self, by: &Admin, now: Stamp) -> Result<()> {
        self.write(|tx| {
            tx.execute("UPDATE clock_events SET reviewed_by = ? WHERE reviewed_by IS NULL", [&by.username])?;
            audit(tx, now, &by.username, "Revisó los avisos del reloj y confirmó que la hora es correcta")
        })
    }

    // ---- audit ----

    pub fn log(&mut self, actor: &str, detail: &str, now: Stamp) -> Result<()> {
        self.write(|tx| audit(tx, now, actor, detail))
    }

    /// Newest first.
    pub fn audit_log(&self, limit: i64) -> Result<Vec<AuditEntry>> {
        let mut q = self.conn.prepare("SELECT * FROM audit_log ORDER BY id DESC LIMIT ?")?;
        let rows = q.query_map([limit], |r| {
            Ok(AuditEntry { at: get_stamp(r, "at_utc", "offset_min")?, actor: r.get("actor")?, detail: r.get("detail")? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

fn check_lock(locked_until: i64, now: Stamp) -> Result<()> {
    // The upper bound keeps a clock moved back from locking someone out for hours.
    match locked_until - now.utc {
        s if (1..=LOCK_SECS).contains(&s) => Err(Error::Locked { seconds: s }),
        _ => Ok(()),
    }
}

fn count_attempt(tx: &Transaction, table: &str, id: i64, ok: bool, failed: i64, now: Stamp) -> Result<()> {
    let (failed, until) = match (ok, failed + 1) {
        (true, _) => (0, 0),
        (false, n) if n >= MAX_FAILS => (0, now.utc + LOCK_SECS),
        (false, n) => (n, 0),
    };
    tx.execute(&format!("UPDATE {table} SET failed = ?, locked_until = ? WHERE id = ?"), params![failed, until, id])?;
    Ok(())
}

fn clock_event(tx: &Transaction, now: Stamp, detail: &str) -> Result<()> {
    tx.execute(
        "INSERT INTO clock_events (at_utc, offset_min, detail) VALUES (?,?,?)",
        params![now.utc, now.offset_min, detail],
    )?;
    audit(tx, now, "Checador", detail)
}

/// Voids a punch and returns its description for the audit log.
fn void(tx: &Transaction, id: i64, employee_id: i64, by: &Admin, now: Stamp) -> Result<String> {
    let found = tx
        .query_row(
            "SELECT kind, at_utc, offset_min FROM punches WHERE id = ? AND employee_id = ? AND voided_utc IS NULL",
            params![id, employee_id],
            |r| Ok((r.get::<_, String>(0)?, get_stamp(r, "at_utc", "offset_min")?)),
        )
        .optional()?;
    let (kind, at) = found.ok_or_else(|| Error::invalid("Esa marca ya estaba anulada."))?;
    tx.execute("UPDATE punches SET voided_utc = ?, voided_by = ? WHERE id = ?", params![now.utc, by.username, id])?;
    Ok(format!("{} {}", Kind::from_code(&kind).map_or("marca", Kind::label), at.dmy_hm()))
}
