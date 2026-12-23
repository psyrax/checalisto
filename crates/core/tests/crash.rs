//! Kills a process while it writes punches, over and over: a confirmed punch must never be lost.

use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
    time::Duration,
};
use checalisto_core::{
    backup::{DataDir, Opened},
    model::{Kind, Stamp},
    store::{EmployeeInput, Store},
};

const START: i64 = 1_772_460_000;

fn stamp(i: i64) -> Stamp {
    Stamp { utc: START + i * 120, offset_min: -360 }
}

fn open(root: &str) -> Store {
    match DataDir::new(root).unwrap().open(stamp(0)).unwrap() {
        Opened::Ready(s) => s,
        Opened::FirstRun => panic!("data vanished"),
        Opened::NeedsRecovery(why) => panic!("{why}"),
    }
}

/// Not a check by itself: the child process that gets killed.
#[test]
fn writer() {
    let Ok(root) = std::env::var("CRASH_ROOT") else { return };
    let mut s = open(&root);
    let id = s.employees(false).unwrap()[0].id;
    let first = s.punches(id, 0, i64::MAX, true).unwrap().len() as i64;
    for i in first..i64::MAX {
        let kind = if s.presence(id, stamp(i)).unwrap().actions()[0] == Kind::In { Kind::In } else { Kind::Out };
        s.punch(id, kind, stamp(i)).unwrap();
        println!("\nOK {}", stamp(i).utc);
        std::io::stdout().flush().unwrap();
    }
}

fn kill_rounds(rounds: u64, seed: u64) -> (usize, usize) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_str().unwrap();
    let mut s = Store::create(&DataDir::new(root).unwrap().db()).unwrap();
    s.setup("Prueba", "jefa", "contraseña-larga", stamp(0)).unwrap();
    let admin = s.login("jefa", "contraseña-larga", stamp(0)).unwrap();
    let (id, _) = s.add_employee(&EmployeeInput { name: "Ana Inventada", position: "", curp: "" }, &admin, stamp(0)).unwrap();
    drop(s);
    let (mut confirmed, mut hot) = (vec![], 0);
    for round in 0..rounds {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "writer", "--nocapture"])
            .env("CRASH_ROOT", root)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let reader = std::thread::spawn(move || {
            out.lines().map_while(Result::ok).filter_map(|l| l.strip_prefix("OK ")?.parse().ok()).collect::<Vec<i64>>()
        });
        std::thread::sleep(Duration::from_micros(120_000 + (round * 7919 + seed * 104_729) % 60_000));
        child.kill().unwrap();
        child.wait().unwrap();
        confirmed.extend(reader.join().unwrap());
        hot += tmp.path().join("checalisto.db-journal").exists() as usize;
        let stored: Vec<i64> = open(root).punches(id, 0, i64::MAX, true).unwrap().iter().map(|p| p.at.utc).collect();
        assert!(confirmed.iter().all(|c| stored.contains(c)), "round {round}: a confirmed punch is missing");
    }
    (confirmed.len(), hot)
}

#[test]
fn killed_while_writing() {
    let jobs: Vec<_> = (0..4).map(|seed| std::thread::spawn(move || kill_rounds(25, seed))).collect();
    let r: Vec<_> = jobs.into_iter().map(|j| j.join().unwrap()).collect();
    let (ok, hot) = r.iter().fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    println!("100 kills, {ok} confirmed punches, all present; {hot} kills left a half-written transaction");
    assert!(ok > 100 && hot > 0, "the test must really interrupt writes");
}
