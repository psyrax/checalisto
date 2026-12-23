//! End-to-end rules against a real file. Everybody here is invented.

use chrono::NaiveDate;
use std::{fs, path::Path};
use checalisto_core::{
    Error, auth,
    backup::{self, DataDir, Opened},
    clock::ClockGuard,
    export,
    model::*,
    report::{self, Status},
    shifts::Presence,
    store::{Admin, EmployeeInput, Store},
};

const MX: i32 = -360;

/// Local (UTC-6) time. 2026-03-02 is a Monday.
fn at(day: u32, h: u32, m: u32) -> Stamp {
    let t = d(day).and_hms_opt(h, m, 0).unwrap().and_utc().timestamp();
    Stamp { utc: t - MX as i64 * 60, offset_min: MX }
}

fn d(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 3, day).unwrap()
}

struct Clinic {
    tmp: tempfile::TempDir,
    dir: DataDir,
    s: Store,
    admin: Admin,
    ana: i64,
    pin: String,
    code: String,
}

fn clinic() -> Clinic {
    let tmp = tempfile::tempdir().unwrap();
    let dir = DataDir::new(tmp.path()).unwrap();
    assert!(matches!(dir.open(at(2, 7, 0)).unwrap(), Opened::FirstRun));
    let mut s = Store::create(&dir.db()).unwrap();
    let code = s.setup("Consultorio de Prueba", "directora", "contraseña-larga", at(2, 7, 0)).unwrap();
    let admin = s.login("Directora", "contraseña-larga", at(2, 7, 0)).unwrap();
    let input = EmployeeInput { name: "Ana Inventada", position: "Recepción", curp: "" };
    let (ana, pin) = s.add_employee(&input, &admin, at(2, 7, 0)).unwrap();
    Clinic { tmp, dir, s, admin, ana, pin, code }
}

fn reopen(dir: &DataDir) -> Store {
    match dir.open(at(2, 7, 0)).unwrap() {
        Opened::Ready(s) => s,
        Opened::FirstRun => panic!("first run"),
        Opened::NeedsRecovery(why) => panic!("recovery: {why}"),
    }
}

impl Clinic {
    fn punch(&mut self, k: Kind, t: Stamp) {
        self.s.punch(self.ana, k, t).unwrap_or_else(|e| panic!("{k:?} {t:?}: {e}"));
    }
    fn nine_to_five(&mut self) {
        let mut w: Week = [Some(Slot { start: 540, end: 1020 }); 7];
        (w[5], w[6]) = (None, None);
        self.s.save_week(self.ana, &w, &self.admin, at(2, 7, 0)).unwrap();
    }
    fn report(&self, from: u32, to: u32, now: Stamp) -> report::Report {
        report::build(&self.s, None, d(from), d(to), now).unwrap()
    }
}

#[test]
fn normal_day_with_break() {
    let mut c = clinic();
    c.nine_to_five();
    c.punch(Kind::In, at(2, 9, 5));
    c.punch(Kind::BreakStart, at(2, 13, 0));
    assert!(matches!(c.s.presence(c.ana, at(2, 13, 5)).unwrap(), Presence::OnBreak { .. }));
    c.punch(Kind::BreakEnd, at(2, 13, 30));
    c.punch(Kind::Out, at(2, 17, 0));
    let r = c.report(2, 2, at(2, 18, 0));
    let x = &r.rows[0];
    assert_eq!((x.gross_secs, x.break_secs, x.net_secs), (28500, 1800, 26700));
    assert_eq!((x.status, x.late_min, x.early_min, x.scheduled_min), (Status::Complete, 0, 0, 480));
}

#[test]
fn double_punch_is_rejected_and_not_stored() {
    let mut c = clinic();
    c.punch(Kind::In, at(2, 9, 0));
    for k in [Kind::In, Kind::Out] {
        let e = c.s.punch(c.ana, k, at(2, 9, 0).plus(5)).unwrap_err();
        assert!(matches!(e, Error::DoublePunch { .. }), "{e}");
        println!("{e}");
    }
    assert_eq!(c.s.punches(c.ana, 0, i64::MAX, true).unwrap().len(), 1);
    // After the minute, a second entry is still wrong because the shift is open.
    assert!(matches!(c.s.punch(c.ana, Kind::In, at(2, 9, 5)), Err(Error::WrongAction)));
}

#[test]
fn shift_across_midnight_belongs_to_its_first_day() {
    let mut c = clinic();
    let mut w: Week = [None; 7];
    w[0] = Some(Slot { start: 22 * 60, end: 6 * 60 });
    c.s.save_week(c.ana, &w, &c.admin, at(2, 7, 0)).unwrap();
    c.punch(Kind::In, at(2, 22, 0));
    c.punch(Kind::Out, at(3, 6, 0));
    let r = c.report(2, 3, at(3, 12, 0));
    assert_eq!(r.rows.len(), 1);
    let x = &r.rows[0];
    assert_eq!((x.date, x.net_secs, x.late_min, x.early_min), (d(2), 8 * 3600, 0, 0));
    // A period that starts the day after must not show a stray exit.
    assert!(c.report(3, 3, at(3, 12, 0)).rows.is_empty());
}

#[test]
fn forgotten_exit_counts_zero_until_corrected() {
    let mut c = clinic();
    c.punch(Kind::In, at(2, 9, 0));
    assert!(matches!(c.s.presence(c.ana, at(3, 9, 0)).unwrap(), Presence::Forgotten { .. }));
    c.punch(Kind::In, at(3, 9, 0));
    let r = c.report(2, 3, at(3, 9, 1));
    assert_eq!((r.rows[0].status, r.rows[0].net_secs), (Status::Incomplete, 0));
    assert_eq!(r.rows[1].status, Status::Open);

    let fix = |c: &mut Clinic, why: &str| c.s.correct_punch(c.ana, None, Kind::Out, at(2, 17, 0), why, &c.admin, at(3, 10, 0));
    assert!(fix(&mut c, " ").is_err(), "a reason is mandatory");
    fix(&mut c, "Olvidó marcar").unwrap();
    let r = c.report(2, 3, at(3, 10, 0));
    assert_eq!((r.rows[0].status, r.rows[0].net_secs, r.rows[0].corrected), (Status::Complete, 8 * 3600, true));
    let log = &c.s.audit_log(1).unwrap()[0];
    println!("{} | {} | {}", log.at.dmy_hm(), log.actor, log.detail);
    assert!(log.actor == "directora" && log.detail.contains("Olvidó marcar"));
}

#[test]
fn corrections_keep_the_original() {
    let mut c = clinic();
    c.punch(Kind::In, at(2, 9, 40));
    let id = c.s.punches(c.ana, 0, i64::MAX, false).unwrap()[0].id;
    c.s.correct_punch(c.ana, Some(id), Kind::In, at(2, 9, 0), "Falla de luz", &c.admin, at(2, 10, 0)).unwrap();
    let all = c.s.punches(c.ana, 0, i64::MAX, true).unwrap();
    assert_eq!(all.len(), 2);
    assert!(all.iter().any(|p| p.id == id && p.voided && p.at == at(2, 9, 40)));
    assert!(c.s.void_punch(c.ana, id, "otra vez", &c.admin, at(2, 10, 1)).is_err(), "already voided");
    assert!(c.s.correct_punch(c.ana, None, Kind::Out, at(5, 9, 0), "futuro", &c.admin, at(2, 10, 0)).is_err());
}

#[test]
fn history_cannot_be_rewritten_with_plain_sql() {
    let mut c = clinic();
    c.punch(Kind::In, at(2, 9, 0));
    let raw = rusqlite::Connection::open(c.dir.db()).unwrap();
    for sql in [
        "DELETE FROM punches",
        "UPDATE punches SET at_utc = at_utc - 3600",
        "UPDATE punches SET at_utc = 1, voided_utc = 1, voided_by = 'x'",
        "DELETE FROM audit_log",
        "UPDATE audit_log SET actor = 'otro'",
    ] {
        let e = raw.execute(sql, []).unwrap_err();
        println!("{sql} -> {e}");
    }
}

#[test]
fn a_change_without_an_author_is_refused() {
    let mut c = clinic();
    let nobody = Admin { username: String::new() };
    assert!(c.s.correct_punch(c.ana, None, Kind::In, at(2, 9, 0), "motivo", &nobody, at(2, 10, 0)).is_err());
    assert!(c.s.reset_pin(c.ana, &nobody, at(2, 10, 0)).is_err());
    assert!(c.s.punches(c.ana, 0, i64::MAX, true).unwrap().is_empty());
}

#[test]
fn clock_moved_back_while_closed_is_flagged_until_reviewed() {
    let mut c = clinic();
    c.s.heartbeat(at(2, 9, 0)).unwrap();
    c.punch(Kind::In, at(2, 9, 0));
    c.s.heartbeat(at(2, 8, 0)).unwrap();
    c.s.heartbeat(at(2, 8, 1)).unwrap();
    let ev = c.s.clock_events().unwrap();
    assert_eq!(ev.len(), 1, "reported once, not every minute");
    println!("{}", ev[0].detail);
    // Still allowed to punch, and the order is what the person did, not what the clock says.
    c.punch(Kind::Out, at(2, 8, 2));
    assert_eq!(c.s.presence(c.ana, at(2, 8, 5)).unwrap(), Presence::Away);
    assert!(c.report(2, 2, at(2, 8, 5)).rows.iter().any(|r| r.clock_suspect));
    c.s.review_clock(&c.admin, at(2, 9, 10)).unwrap();
    assert!(c.s.clock_events().unwrap().is_empty());
}

#[test]
fn clock_moved_while_open_and_timezone_change() {
    let mut g = ClockGuard::new(1000, 50);
    assert_eq!(g.observe(1060, 110), None);
    assert_eq!(g.observe(1060 + 90 + 60, 170), None, "a small internet time sync is fine");
    let j = g.observe(1000 + 1200 + 180, 230).unwrap();
    assert_eq!(j.seconds, 1200);
    assert_eq!(g.observe(1000 + 1200 + 240, 290), None);
    assert!(g.observe(1000 + 300, 350).unwrap().seconds < 0);

    let mut c = clinic();
    c.s.record_jump(j, at(2, 9, 20)).unwrap();
    c.s.heartbeat(at(2, 9, 21)).unwrap();
    assert_eq!(c.s.clock_events().unwrap().len(), 1);
    c.s.heartbeat(Stamp { offset_min: -300, ..at(2, 9, 22) }).unwrap();
    for e in c.s.clock_events().unwrap() {
        println!("{}", e.detail);
    }
    assert_eq!(c.s.clock_events().unwrap().len(), 2);
}

#[test]
fn pin_rules_and_lock() {
    let mut c = clinic();
    c.s.verify_pin(c.ana, &c.pin.clone(), at(2, 9, 0)).unwrap();
    assert!(c.s.employee(c.ana).unwrap().pin_temporary);
    for bad in ["1234", "0000", "9876", "123", "12a4", "1234567"] {
        assert!(c.s.set_own_pin(c.ana, bad, at(2, 9, 0)).is_err(), "{bad}");
    }
    let temporary = c.pin.clone();
    for _ in 0..6 {
        assert!(c.s.set_own_pin(c.ana, &temporary, at(2, 9, 0)).is_err(), "administration knows that one");
    }
    let mine = if temporary == "7294" { "8305" } else { "7294" };
    c.s.set_own_pin(c.ana, mine, at(2, 9, 0)).unwrap();
    for _ in 0..4 {
        assert!(matches!(c.s.verify_pin(c.ana, "5555", at(2, 9, 0)), Err(Error::WrongPin { .. })));
    }
    assert!(matches!(c.s.verify_pin(c.ana, "5555", at(2, 9, 0)), Err(Error::Locked { .. })));
    assert!(matches!(c.s.verify_pin(c.ana, mine, at(2, 9, 0).plus(30)), Err(Error::Locked { seconds: 30 })));
    c.s.verify_pin(c.ana, mine, at(2, 9, 0).plus(61)).unwrap();
    let bytes = fs::read(c.dir.db()).unwrap();
    let has = |s: &str| bytes.windows(s.len()).any(|w| w == s.as_bytes());
    assert!(!has("contraseña-larga") && !has(&c.code), "no secret in clear");
}

#[test]
fn admin_access() {
    let mut c = clinic();
    assert!(matches!(c.s.login("directora", "otra", at(2, 8, 0)), Err(Error::WrongPassword)));
    assert!(c.s.remove_admin("directora", &c.admin, at(2, 8, 0)).is_err(), "last one stays");
    assert!(c.s.recover("directora", "AAAA-BBBB-CCCC-DDDD", "nueva-clave-1", at(2, 8, 0)).is_err());
    let typed = c.code.to_lowercase().replace('-', " ");
    let fresh = c.s.recover("directora", &typed, "nueva-clave-1", at(2, 8, 0)).unwrap();
    assert_ne!(fresh, c.code);
    assert!(c.s.recover("directora", &c.code, "nueva-clave-2", at(2, 8, 0)).is_err(), "the code is spent");
    c.s.login("directora", "nueva-clave-1", at(2, 8, 0)).unwrap();
    assert!(auth::check_password("corta").is_err());
}

#[test]
fn schedule_changes_do_not_touch_the_past() {
    let mut c = clinic();
    c.nine_to_five();
    c.punch(Kind::In, at(2, 9, 30));
    c.punch(Kind::Out, at(2, 16, 0));
    c.s.save_week(c.ana, &[Some(Slot { start: 660, end: 1020 }); 7], &c.admin, at(4, 7, 0)).unwrap();
    let note = DayNote { employee_id: c.ana, date: d(5), kind: "Permiso".into(), note: "médico".into() };
    c.s.save_note(&note, &c.admin, at(4, 7, 0)).unwrap();
    let r = c.report(2, 6, at(6, 12, 0));
    let got: Vec<_> = r.rows.iter().map(|r| (r.date, r.status, r.late_min, r.early_min)).collect();
    assert_eq!(got, [
        (d(2), Status::Complete, 30, 60),
        (d(3), Status::Absent, 0, 0),
        (d(4), Status::Absent, 0, 0),
        (d(5), Status::Excused, 0, 0),
        // The 6th is still running at noon, so it is not an absence yet.
    ]);
    assert_eq!((r.summaries[0].absences, r.summaries[0].late_count, r.summaries[0].days), (2, 1, 1));
}

#[test]
fn damaged_or_missing_data_never_starts_empty() {
    let mut c = clinic();
    c.punch(Kind::In, at(2, 9, 0));
    let b = c.dir.backup(&c.s, at(2, 9, 30)).unwrap();
    c.punch(Kind::Out, at(2, 17, 0));
    let Clinic { tmp, dir, s, ana, .. } = c;
    drop(s);
    let why = || match dir.open(at(2, 18, 0)).unwrap() {
        Opened::NeedsRecovery(w) => println!("{w}"),
        _ => panic!("should ask for recovery"),
    };
    let good = fs::read(dir.db()).unwrap();
    // Garbage in the middle, garbage at the start, truncated, empty, gone.
    let mut middle = good.clone();
    middle[4096..12288].fill(0xAA);
    for bytes in [middle, b"esto no es una base".to_vec(), good[..good.len() / 2].to_vec(), vec![]] {
        fs::write(dir.db(), bytes).unwrap();
        why();
    }
    fs::write(tmp.path().join("checalisto.db-journal"), b"stale").unwrap();
    assert!(matches!(dir.restore(&b, "directora", "mala", at(2, 18, 0)), Err(Error::WrongPassword)));
    let (s, _) = dir.restore(&b, "directora", "contraseña-larga", at(2, 18, 0)).unwrap();
    assert_eq!(s.punches(ana, 0, i64::MAX, false).unwrap().len(), 1, "back to the backup's content");
    assert!(!tmp.path().join("checalisto.db-journal").exists());
    let kept = |p: &Path| p.file_name().unwrap().to_string_lossy().starts_with("antes-de-restaurar-");
    assert!(fs::read_dir(tmp.path()).unwrap().any(|e| kept(&e.unwrap().path())), "damaged file is kept");
    drop(s);
    fs::remove_file(dir.db()).unwrap();
    why();
}

#[test]
fn backups_rotate_and_copy_to_a_second_folder() {
    let c = clinic();
    assert!(c.dir.backup_due(at(2, 9, 0)).unwrap());
    // Forty days, three a day: the last 48 stay whole (16 days), then one per day up to 30 days.
    let hours = |day: i64, h: i64| at(2, 9, 0).plus(day * 86400 + h * 3600);
    let mut one = c.dir.backup(&c.s, hours(0, 0)).unwrap();
    let bytes = fs::read(&one).unwrap();
    for (day, h) in (0..40).flat_map(|d| (0..3).map(move |h| (d, h))).skip(1) {
        one.set_file_name(format!("checalisto-{}.db", hours(day, h).local().format("%Y%m%d-%H%M%S")));
        fs::write(&one, &bytes).unwrap();
    }
    fs::write(c.dir.backups_dir().join("foto.db"), "ajeno").unwrap();
    c.dir.backup(&c.s, hours(39, 3)).unwrap();
    let left = c.dir.backups().unwrap();
    assert_eq!(left.len(), 48 + 14);
    let days: std::collections::BTreeSet<_> = left.iter().filter_map(|p| Some(backup::taken_at(p)?.date())).collect();
    assert_eq!(days.len(), 30);
    assert!(c.dir.backups_dir().join("foto.db").exists(), "files that are not ours are left alone");
    assert!(!c.dir.backup_due(hours(39, 3).plus(3000)).unwrap() && c.dir.backup_due(hours(39, 4)).unwrap());
    assert!(c.dir.backup_due(hours(38, 0)).unwrap(), "the clock went back");
    let usb = tempfile::tempdir().unwrap();
    let newest = &c.dir.backups().unwrap()[0];
    c.dir.copy_to_extra(newest, usb.path().to_str().unwrap()).unwrap();
    assert_eq!(fs::read_dir(usb.path()).unwrap().count(), 1);
    let e = c.dir.copy_to_extra(newest, "/no/existe").unwrap_err();
    println!("{e}");
    // A stranger's database is refused.
    let alien = usb.path().join("checalisto-x.db");
    rusqlite::Connection::open(&alien).unwrap().execute_batch("CREATE TABLE t (a)").unwrap();
    assert!(matches!(c.dir.restore(&alien, "a", "b", at(2, 9, 0)), Err(Error::Damaged(_))));
}

#[test]
fn exports() {
    let mut c = clinic();
    c.s.add_employee(&EmployeeInput { name: "=1+1 Peña", position: "", curp: "" }, &c.admin, at(2, 7, 0)).unwrap();
    c.nine_to_five();
    c.punch(Kind::In, at(2, 9, 0));
    c.punch(Kind::Out, at(2, 16, 30));
    let (r, cfg) = (c.report(2, 3, at(4, 8, 0)), c.s.settings().unwrap());
    let (csv, xlsx) = (c.tmp.path().join("r.csv"), c.tmp.path().join("r.xlsx"));
    export::csv(&r, &cfg, &csv).unwrap();
    export::xlsx(&r, &cfg, at(4, 8, 0), &xlsx).unwrap();
    let text = fs::read_to_string(&csv).unwrap();
    println!("{text}");
    assert!(text.starts_with('\u{feff}') && text.contains("09:00,16:30,7:30,0:00,7:30,7.50,8.00,0,30,Completo"));
    assert!(fs::read(&xlsx).unwrap().starts_with(b"PK"));
    assert!(export::csv(&r, &cfg, Path::new("/no/existe/r.csv")).is_err());
}

#[test]
fn full_disk_is_reported_and_loses_nothing() {
    let mut c = clinic();
    c.punch(Kind::In, at(2, 9, 0));
    // SQLite's own page limit raises the same error as a full disk.
    let full = |s: &Store, pages: i64| s.set_page_limit(pages).unwrap();
    full(&c.s, 1);
    let mut failed = None;
    for i in 1..2000 {
        let k = c.s.presence(c.ana, at(2, 9, 0).plus(i * 120)).unwrap().actions()[0];
        if let Err(e) = c.s.punch(c.ana, k, at(2, 9, 0).plus(i * 120)) {
            failed = Some((i, e));
            break;
        }
    }
    let (n, e) = failed.expect("the disk should fill up");
    println!("after {n} punches: {e}");
    assert!(matches!(e, Error::DiskFull));
    drop(c.s);
    let mut s = reopen(&c.dir);
    assert_eq!(s.punches(c.ana, 0, i64::MAX, true).unwrap().len() as i64, n, "every confirmed punch is there");
    let k = s.presence(c.ana, at(2, 9, 0).plus(n * 120)).unwrap().actions()[0];
    s.punch(c.ana, k, at(2, 9, 0).plus(n * 120)).unwrap();
}

/// After 18:00 in Mexico City it is already tomorrow in UTC: the easiest hour to get the day wrong.
#[test]
fn evening_punch_in_mexico_city_stays_on_its_local_day() {
    let mut c = clinic();
    c.nine_to_five();
    let (start, end) = (at(3, 18, 30), at(3, 23, 45));
    assert_eq!(chrono::DateTime::from_timestamp(start.utc, 0).unwrap().date_naive(), d(4), "already the 4th in UTC");
    c.punch(Kind::In, start);
    let Presence::Working { since } = c.s.presence(c.ana, at(3, 19, 8)).unwrap() else { panic!("should be working") };
    assert_eq!(since.dmy_hm(), "03/03/2026 18:30");
    let open = c.report(3, 4, at(3, 19, 8));
    assert_eq!(open.rows.iter().map(|r| (r.date, r.status)).collect::<Vec<_>>(), [(d(3), Status::Open)], "no absence");
    c.punch(Kind::Out, end);
    let r = c.report(3, 3, at(4, 0, 30));
    assert_eq!((r.rows.len(), r.rows[0].date, r.rows[0].status), (1, d(3), Status::Complete));
    assert_eq!((r.rows[0].end.unwrap().hm().as_str(), r.rows[0].net_secs), ("23:45", 18900));
    assert!(c.report(4, 4, at(4, 0, 30)).rows.is_empty(), "nothing leaks into the next day");
}

/// Same thing through the operating system's own time zone, which is what the app really uses.
#[cfg(unix)]
#[test]
fn system_zone_of_mexico_city_is_honored() {
    if std::env::var_os("ZONE_CHILD").is_some() {
        let s = Stamp::from_wall(d(3).and_hms_opt(19, 8, 0).unwrap()).unwrap();
        assert_eq!((s, s.date(), s.hm().as_str()), (at(3, 19, 8), d(3), "19:08"));
        assert_eq!(Stamp::now().offset_min, MX);
        return;
    }
    let ok = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "system_zone_of_mexico_city_is_honored"])
        .env("ZONE_CHILD", "1")
        .env("TZ", "America/Mexico_City")
        .status()
        .unwrap();
    assert!(ok.success());
}

/// The counter that catches clock changes must agree with real elapsed time.
#[test]
fn uptime_counter_advances() {
    let (a, t) = (checalisto_core::clock::uptime_secs(), std::time::Instant::now());
    std::thread::sleep(std::time::Duration::from_millis(1200));
    let (b, real) = (checalisto_core::clock::uptime_secs(), t.elapsed().as_secs() as i64);
    assert!(a > 0 && (b - a - real).abs() <= 1, "{a} {b} {real}");
}
