CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;

CREATE TABLE admins (
  id INTEGER PRIMARY KEY,
  username TEXT NOT NULL UNIQUE COLLATE NOCASE,
  password_hash TEXT NOT NULL,
  active INTEGER NOT NULL DEFAULT 1,
  failed INTEGER NOT NULL DEFAULT 0,
  locked_until INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE employees (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  position TEXT NOT NULL DEFAULT '',
  curp TEXT NOT NULL DEFAULT '',
  pin_hash TEXT NOT NULL,
  pin_temporary INTEGER NOT NULL DEFAULT 1,
  active_from TEXT NOT NULL,
  active_to TEXT,
  failed INTEGER NOT NULL DEFAULT 0,
  locked_until INTEGER NOT NULL DEFAULT 0
);

-- Each save adds a full week valid from a date, so a new schedule never changes past reports.
CREATE TABLE schedules (
  employee_id INTEGER NOT NULL REFERENCES employees(id),
  valid_from TEXT NOT NULL,
  weekday INTEGER NOT NULL CHECK (weekday BETWEEN 0 AND 6),
  start_min INTEGER,
  end_min INTEGER,
  PRIMARY KEY (employee_id, valid_from, weekday)
) WITHOUT ROWID;

CREATE TABLE punches (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  employee_id INTEGER NOT NULL REFERENCES employees(id),
  kind TEXT NOT NULL CHECK (kind IN ('in','break_start','break_end','out')),
  at_utc INTEGER NOT NULL,
  offset_min INTEGER NOT NULL,
  recorded_utc INTEGER NOT NULL,
  by_admin TEXT CHECK (by_admin <> ''),
  reason TEXT NOT NULL DEFAULT '',
  clock_suspect INTEGER NOT NULL DEFAULT 0,
  replaces INTEGER REFERENCES punches(id),
  voided_utc INTEGER,
  voided_by TEXT CHECK (voided_by <> '')
);
CREATE INDEX punches_by_employee ON punches (employee_id, at_utc);

CREATE TRIGGER punches_keep BEFORE DELETE ON punches
BEGIN SELECT RAISE(ABORT, 'punches are never deleted'); END;
CREATE TRIGGER punches_void_once BEFORE UPDATE ON punches
WHEN OLD.voided_utc IS NOT NULL OR NEW.voided_utc IS NULL OR NEW.voided_by IS NULL
  OR NEW.id IS NOT OLD.id OR NEW.employee_id IS NOT OLD.employee_id OR NEW.kind IS NOT OLD.kind
  OR NEW.at_utc IS NOT OLD.at_utc OR NEW.offset_min IS NOT OLD.offset_min
  OR NEW.recorded_utc IS NOT OLD.recorded_utc OR NEW.by_admin IS NOT OLD.by_admin
  OR NEW.reason IS NOT OLD.reason OR NEW.clock_suspect IS NOT OLD.clock_suspect
  OR NEW.replaces IS NOT OLD.replaces
BEGIN SELECT RAISE(ABORT, 'a punch can only be voided, once'); END;

CREATE TABLE day_notes (
  employee_id INTEGER NOT NULL REFERENCES employees(id),
  date TEXT NOT NULL,
  kind TEXT NOT NULL,
  note TEXT NOT NULL DEFAULT '',
  PRIMARY KEY (employee_id, date)
) WITHOUT ROWID;

CREATE TABLE clock_events (
  id INTEGER PRIMARY KEY,
  at_utc INTEGER NOT NULL,
  offset_min INTEGER NOT NULL,
  detail TEXT NOT NULL,
  reviewed_by TEXT
);

CREATE TABLE audit_log (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  at_utc INTEGER NOT NULL,
  offset_min INTEGER NOT NULL,
  actor TEXT NOT NULL CHECK (actor <> ''),
  detail TEXT NOT NULL
);
CREATE TRIGGER audit_no_update BEFORE UPDATE ON audit_log
BEGIN SELECT RAISE(ABORT, 'the audit log is append-only'); END;
CREATE TRIGGER audit_no_delete BEFORE DELETE ON audit_log
BEGIN SELECT RAISE(ABORT, 'the audit log is append-only'); END;
