//! Turns a list of punches into shifts. Pure logic: nothing here guesses a missing punch.

use crate::model::{Kind, Punch, Stamp};
use chrono::NaiveDate;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShiftState {
    Complete,
    Open,
    /// A punch is missing. Counts zero hours until an administrator fixes it.
    Incomplete,
}

#[derive(Debug, Clone)]
pub struct Shift {
    pub employee_id: i64,
    pub start: Option<Stamp>,
    pub end: Option<Stamp>,
    pub breaks: Vec<(Stamp, Option<Stamp>)>,
    pub state: ShiftState,
    pub corrected: bool,
    pub clock_suspect: bool,
    first: Stamp,
}

impl Shift {
    fn begin(p: &Punch) -> Self {
        Shift {
            employee_id: p.employee_id,
            start: None,
            end: None,
            breaks: vec![],
            state: ShiftState::Incomplete,
            corrected: false,
            clock_suspect: false,
            first: p.at,
        }
    }

    /// The day the shift belongs to: the day it started, even if it ends after midnight.
    pub fn date(&self) -> NaiveDate {
        self.first.date()
    }

    pub fn gross_secs(&self) -> i64 {
        match (self.state, self.start, self.end) {
            (ShiftState::Complete, Some(a), Some(b)) => (b.utc - a.utc).max(0),
            _ => 0,
        }
    }

    pub fn break_secs(&self) -> i64 {
        if self.state != ShiftState::Complete {
            return 0;
        }
        self.breaks.iter().filter_map(|(a, b)| Some(b.as_ref()?.utc - a.utc)).sum()
    }

    pub fn net_secs(&self) -> i64 {
        self.gross_secs() - self.break_secs()
    }
}

/// `punches`: one employee, not voided, sorted by time.
pub fn build(punches: &[Punch], now: Stamp, max_shift_hours: i64) -> Vec<Shift> {
    let mut done = vec![];
    let mut cur: Option<Shift> = None;
    for p in punches {
        if p.kind == Kind::In {
            done.extend(cur.take()); // still Incomplete: its exit never came
        }
        let s = cur.get_or_insert_with(|| Shift::begin(p));
        s.corrected |= p.by_admin;
        s.clock_suspect |= p.clock_suspect;
        match p.kind {
            Kind::In => s.start = Some(p.at),
            Kind::BreakStart => {
                if s.breaks.last().is_none_or(|b| b.1.is_some()) {
                    s.breaks.push((p.at, None));
                }
            }
            Kind::BreakEnd => {
                if let Some(b) = s.breaks.last_mut().filter(|b| b.1.is_none()) {
                    b.1 = Some(p.at);
                }
            }
            Kind::Out => {
                s.end = Some(p.at);
                if let Some(b) = s.breaks.last_mut().filter(|b| b.1.is_none()) {
                    b.1 = Some(p.at);
                }
                if s.start.is_some() {
                    s.state = ShiftState::Complete;
                }
                done.extend(cur.take());
            }
        }
    }
    if let Some(mut s) = cur {
        if s.start.is_some_and(|a| now.utc - a.utc <= max_shift_hours * 3600) {
            s.state = ShiftState::Open;
        }
        done.push(s);
    }
    done
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Away,
    Working { since: Stamp },
    OnBreak { since: Stamp },
    /// The last shift was never closed and is too old to still be running.
    Forgotten { since: Stamp },
}

impl Presence {
    /// What the employee may record now; the first one is the most likely.
    pub fn actions(self) -> &'static [Kind] {
        match self {
            Presence::Away | Presence::Forgotten { .. } => &[Kind::In],
            Presence::Working { .. } => &[Kind::Out, Kind::BreakStart],
            Presence::OnBreak { .. } => &[Kind::BreakEnd, Kind::Out],
        }
    }
}

pub fn presence(punches: &[Punch], now: Stamp, max_shift_hours: i64) -> Presence {
    let shifts = build(punches, now, max_shift_hours);
    let Some(last) = shifts.last() else { return Presence::Away };
    match (last.state, last.start) {
        (ShiftState::Open, Some(start)) => match last.breaks.last() {
            Some((since, None)) => Presence::OnBreak { since: *since },
            _ => Presence::Working { since: start },
        },
        (ShiftState::Incomplete, Some(since)) => Presence::Forgotten { since },
        _ => Presence::Away,
    }
}
