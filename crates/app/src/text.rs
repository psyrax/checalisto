//! Spanish dates and small text helpers.

use chrono::{Datelike, NaiveDate, NaiveTime};
use checalisto_core::{Error, Result, model::Stamp};

pub const DAYS: [&str; 7] = ["lunes", "martes", "miércoles", "jueves", "viernes", "sábado", "domingo"];
const MONTHS: [&str; 12] = [
    "enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre",
    "diciembre",
];

fn weekday(d: NaiveDate) -> &'static str {
    DAYS[d.weekday().num_days_from_monday() as usize]
}

pub fn long_date(d: NaiveDate) -> String {
    format!("{} {} de {} de {}", weekday(d), d.day(), MONTHS[d.month0() as usize], d.year())
}

/// "lun 02/03"
pub fn short_day(d: NaiveDate) -> String {
    format!("{} {}", weekday(d).chars().take(3).collect::<String>(), d.format("%d/%m"))
}

pub fn dmy(d: NaiveDate) -> String {
    d.format("%d/%m/%Y").to_string()
}

pub fn parse_date(s: &str) -> Result<NaiveDate> {
    let s = s.trim().replace(['-', '.', ' '], "/");
    NaiveDate::parse_from_str(&s, "%d/%m/%Y")
        .ok()
        .filter(|d| (2000..2100).contains(&d.year()))
        .ok_or_else(|| Error::invalid("La fecha va como día/mes/año, por ejemplo 05/03/2026."))
}

pub fn parse_time(s: &str) -> Result<NaiveTime> {
    let s = s.trim().replace('.', ":");
    let s = if s.contains(':') { s } else { format!("{s}:00") };
    NaiveTime::parse_from_str(&s, "%H:%M")
        .map_err(|_| Error::invalid("La hora va en formato de 24 horas, por ejemplo 09:00 o 17:30."))
}

pub fn initials(name: &str) -> String {
    name.split_whitespace().take(2).filter_map(|w| w.chars().next()).flat_map(char::to_uppercase).collect()
}

pub fn hm(t: Option<Stamp>) -> String {
    t.map_or_else(|| "—".into(), |t| t.hm())
}

pub fn minutes(m: i64) -> String {
    if m == 0 { String::new() } else { format!("{m} min") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_times() {
        let d = parse_date(" 5-3-2026 ").unwrap();
        assert_eq!((dmy(d).as_str(), short_day(d).as_str()), ("05/03/2026", "jue 05/03"));
        assert_eq!(long_date(d), "jueves 5 de marzo de 2026");
        assert!(parse_date("31/02/2026").is_err() && parse_date("05/03/26").is_err() && parse_date("").is_err());
        assert_eq!(parse_time("9").unwrap(), parse_time("09.00").unwrap());
        assert!(parse_time("25:00").is_err() && parse_time("").is_err());
        assert_eq!(initials("érika  de la Prueba"), "ÉD");
    }
}
