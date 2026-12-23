//! Attendance for a period: one row per shift, absence or noted day.

use crate::{
    Result,
    model::{Employee, Punch, Stamp},
    shifts::{self, Shift, ShiftState},
    store::Store,
};
use chrono::{NaiveDate, TimeDelta, Timelike};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Complete,
    Open,
    Incomplete,
    Absent,
    /// No punches, but the day has a note (vacation, leave...).
    Excused,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::Complete => "Completo",
            Status::Open => "En curso",
            Status::Incomplete => "Incompleto",
            Status::Absent => "Falta",
            Status::Excused => "Justificado",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ReportRow {
    pub employee: Employee,
    pub date: NaiveDate,
    pub start: Option<Stamp>,
    pub end: Option<Stamp>,
    pub gross_secs: i64,
    pub break_secs: i64,
    pub net_secs: i64,
    pub scheduled_min: i64,
    pub late_min: i64,
    pub early_min: i64,
    pub status: Status,
    pub corrected: bool,
    pub clock_suspect: bool,
    pub note: String,
}

impl ReportRow {
    fn empty(e: &Employee, date: NaiveDate, status: Status) -> Self {
        ReportRow {
            employee: e.clone(),
            date,
            start: None,
            end: None,
            gross_secs: 0,
            break_secs: 0,
            net_secs: 0,
            scheduled_min: 0,
            late_min: 0,
            early_min: 0,
            status,
            corrected: false,
            clock_suspect: false,
            note: String::new(),
        }
    }

    pub fn remarks(&self) -> String {
        let mut v = vec![];
        if self.corrected {
            v.push("Corregido".to_string());
        }
        if self.clock_suspect {
            v.push("Reloj en duda".into());
        }
        if !self.note.is_empty() {
            v.push(self.note.clone());
        }
        v.join(" · ")
    }
}

#[derive(Debug, Clone)]
pub struct Summary {
    pub employee: Employee,
    pub days: i64,
    pub gross_secs: i64,
    pub break_secs: i64,
    pub net_secs: i64,
    pub scheduled_min: i64,
    pub late_count: i64,
    pub late_min: i64,
    pub absences: i64,
    pub incomplete: i64,
}

#[derive(Debug, Clone)]
pub struct Report {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub rows: Vec<ReportRow>,
    pub summaries: Vec<Summary>,
}

/// `employee_id`: None for everybody, including people who left during the period.
pub fn build(store: &Store, employee_id: Option<i64>, from: NaiveDate, to: NaiveDate, now: Stamp) -> Result<Report> {
    let mut report = Report { from, to, rows: vec![], summaries: vec![] };
    for e in store.employees(true)? {
        if employee_id.is_some_and(|id| id != e.id) {
            continue;
        }
        let rows = rows_for(store, &e, from, to, now)?;
        // Someone who left before the period, with nothing to show, would only be noise.
        if rows.is_empty() && !e.active {
            continue;
        }
        report.summaries.push(summarize(&e, &rows));
        report.rows.extend(rows);
    }
    Ok(report)
}

fn rows_for(store: &Store, e: &Employee, from: NaiveDate, to: NaiveDate, now: Stamp) -> Result<Vec<ReportRow>> {
    let cfg = store.settings()?;
    let day_utc = |d: NaiveDate| d.and_hms_opt(0, 0, 0).unwrap_or_default().and_utc().timestamp();
    // The margin pairs shifts that cross the edges of the period and covers any UTC offset.
    let punches: Vec<Punch> = store.punches(e.id, day_utc(from) - 3 * 86400, day_utc(to) + 4 * 86400, false)?;
    let shifts = shifts::build(&punches, now, cfg.max_shift_hours);
    let notes = store.notes(e.id, from, to)?;
    let mut rows = vec![];
    let mut date = from;
    while date <= to {
        let today: Vec<&Shift> = shifts.iter().filter(|s| s.date() == date).collect();
        let slot = store.slot_on(e.id, date)?;
        let note = notes.iter().find(|n| n.date == date);
        let note_text = note.map(|n| format!("{} {}", n.kind, n.note).trim().to_string()).unwrap_or_default();
        let since_midnight = |t: Stamp| (t.local() - date.and_hms_opt(0, 0, 0).unwrap_or_default()).num_minutes();
        let first_row = rows.len();

        for (i, s) in today.iter().enumerate() {
            let mut r = ReportRow::empty(e, date, match s.state {
                ShiftState::Complete => Status::Complete,
                ShiftState::Open => Status::Open,
                ShiftState::Incomplete => Status::Incomplete,
            });
            (r.start, r.end) = (s.start, s.end);
            (r.gross_secs, r.break_secs, r.net_secs) = (s.gross_secs(), s.break_secs(), s.net_secs());
            (r.corrected, r.clock_suspect) = (s.corrected, s.clock_suspect);
            if let Some(slot) = slot {
                if i == 0 {
                    r.scheduled_min = slot.minutes();
                    let late = s.start.map_or(0, |t| since_midnight(t) - slot.start);
                    r.late_min = if late > cfg.tolerance_min { late } else { 0 };
                }
                if i + 1 == today.len() && s.state == ShiftState::Complete {
                    let early = s.end.map_or(0, |t| slot.end_abs() - since_midnight(t));
                    r.early_min = if early > cfg.tolerance_min { early } else { 0 };
                }
            }
            rows.push(r);
        }

        if today.is_empty() {
            let employed = date >= e.active_from && e.active_to.is_none_or(|t| date < t);
            let over = date < now.date()
                || (date == now.date()
                    && slot.is_some_and(|s| (now.local().num_seconds_from_midnight() / 60) as i64 >= s.end_abs()));
            if note.is_some() {
                rows.push(ReportRow::empty(e, date, Status::Excused));
            } else if let Some(slot) = slot.filter(|_| employed && over) {
                let mut r = ReportRow::empty(e, date, Status::Absent);
                r.scheduled_min = slot.minutes();
                rows.push(r);
            }
        }
        if let Some(r) = rows.get_mut(first_row) {
            r.note = note_text;
        }
        date += TimeDelta::days(1);
    }
    Ok(rows)
}

fn summarize(e: &Employee, rows: &[ReportRow]) -> Summary {
    let sum = |f: fn(&ReportRow) -> i64| rows.iter().map(f).sum::<i64>();
    let count = |s: Status| rows.iter().filter(|r| r.status == s).count() as i64;
    let mut days: Vec<NaiveDate> = rows.iter().filter(|r| r.start.is_some()).map(|r| r.date).collect();
    days.dedup();
    Summary {
        employee: e.clone(),
        days: days.len() as i64,
        gross_secs: sum(|r| r.gross_secs),
        break_secs: sum(|r| r.break_secs),
        net_secs: sum(|r| r.net_secs),
        scheduled_min: sum(|r| r.scheduled_min),
        late_count: rows.iter().filter(|r| r.late_min > 0).count() as i64,
        late_min: sum(|r| r.late_min),
        absences: count(Status::Absent),
        incomplete: count(Status::Incomplete),
    }
}

/// 27000 -> "7:30"
pub fn hhmm(secs: i64) -> String {
    format!("{}:{:02}", secs / 3600, secs % 3600 / 60)
}
