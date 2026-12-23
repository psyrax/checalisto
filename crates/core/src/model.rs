use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, Offset, TimeDelta, TimeZone};

/// A moment as the PC saw it: UTC seconds plus the local offset in force right then.
/// Keeping the offset means a later timezone change never rewrites past reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub utc: i64,
    pub offset_min: i32,
}

impl Stamp {
    pub fn now() -> Self {
        Self::from_local(Local::now())
    }

    fn from_local(t: DateTime<Local>) -> Self {
        Stamp { utc: t.timestamp(), offset_min: t.offset().fix().local_minus_utc() / 60 }
    }

    /// Interprets a wall-clock time typed by an administrator.
    pub fn from_wall(t: NaiveDateTime) -> Option<Self> {
        Local.from_local_datetime(&t).earliest().map(Self::from_local)
    }

    pub fn local(&self) -> NaiveDateTime {
        DateTime::from_timestamp(self.utc, 0).unwrap_or_default().naive_utc()
            + TimeDelta::minutes(self.offset_min as i64)
    }

    pub fn date(&self) -> NaiveDate {
        self.local().date()
    }

    pub fn hm(&self) -> String {
        self.local().format("%H:%M").to_string()
    }

    pub fn dmy_hm(&self) -> String {
        self.local().format("%d/%m/%Y %H:%M").to_string()
    }

    pub fn plus(&self, seconds: i64) -> Self {
        Stamp { utc: self.utc + seconds, ..*self }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    In,
    BreakStart,
    BreakEnd,
    Out,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::In, Kind::BreakStart, Kind::BreakEnd, Kind::Out];

    pub fn code(self) -> &'static str {
        match self {
            Kind::In => "in",
            Kind::BreakStart => "break_start",
            Kind::BreakEnd => "break_end",
            Kind::Out => "out",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.code() == code)
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::In => "entrada",
            Kind::BreakStart => "salida a descanso",
            Kind::BreakEnd => "regreso de descanso",
            Kind::Out => "salida",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Punch {
    pub id: i64,
    pub employee_id: i64,
    pub kind: Kind,
    pub at: Stamp,
    /// Entered or changed by an administrator.
    pub by_admin: bool,
    /// Recorded while a clock problem was unreviewed.
    pub clock_suspect: bool,
    pub reason: String,
    pub voided: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Employee {
    pub id: i64,
    pub name: String,
    pub position: String,
    pub curp: String,
    pub active: bool,
    pub pin_temporary: bool,
    pub active_from: NaiveDate,
    pub active_to: Option<NaiveDate>,
}

/// Minutes since midnight. `end <= start` means the slot ends the next day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub start: i64,
    pub end: i64,
}

impl Slot {
    /// End measured from the start day's midnight.
    pub fn end_abs(&self) -> i64 {
        if self.end <= self.start { self.end + 1440 } else { self.end }
    }

    pub fn minutes(&self) -> i64 {
        self.end_abs() - self.start
    }
}

/// Monday first.
pub type Week = [Option<Slot>; 7];

#[derive(Debug, Clone)]
pub struct DayNote {
    pub employee_id: i64,
    pub date: NaiveDate,
    pub kind: String,
    pub note: String,
}

pub const NOTE_KINDS: [&str; 5] = ["Vacaciones", "Permiso", "Incapacidad", "Día festivo", "Otra"];

#[derive(Debug, Clone)]
pub struct Settings {
    pub clinic_name: String,
    /// RFC or employer registration, printed on reports.
    pub employer_id: String,
    pub tolerance_min: i64,
    pub max_shift_hours: i64,
    pub extra_backup_dir: String,
}
