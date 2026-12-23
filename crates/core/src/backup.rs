//! Data folder layout, backups and recovery.

use crate::{
    Error, Result,
    model::Stamp,
    store::{Admin, Store, open_checked},
};
use chrono::NaiveDateTime;
use rusqlite::OpenFlags;
use std::{
    fs,
    path::{Path, PathBuf},
};

const DB_NAME: &str = "checalisto.db";
const DIR_NAME: &str = "respaldos";
const PREFIX: &str = "checalisto-";
/// Every recent backup is kept, then one per day.
const KEEP_RECENT: usize = 48;
const KEEP_DAYS: usize = 30;
const EVERY_SECS: i64 = 3600;

pub struct DataDir {
    root: PathBuf,
}

pub enum Opened {
    Ready(Store),
    /// Nothing here yet: no database and no backups.
    FirstRun,
    /// The database is damaged or gone. Never replaced by an empty one silently.
    NeedsRecovery(String),
}

impl DataDir {
    pub fn new(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        fs::create_dir_all(root.join(DIR_NAME))?;
        Ok(DataDir { root })
    }

    pub fn db(&self) -> PathBuf {
        self.root.join(DB_NAME)
    }

    pub fn backups_dir(&self) -> PathBuf {
        self.root.join(DIR_NAME)
    }

    pub fn open(&self, now: Stamp) -> Result<Opened> {
        if !self.db().try_exists()? {
            return Ok(if self.backups()?.is_empty() {
                Opened::FirstRun
            } else {
                Opened::NeedsRecovery("No se encontró el archivo de datos, pero sí hay respaldos.".into())
            });
        }
        match Store::open(&self.db(), |s| self.backup(s, now).map(drop)) {
            // Setup was interrupted before the first administrator existed; there is nothing to lose.
            Ok(s) if !s.is_set_up()? => {
                drop(s);
                self.set_aside("incompleto", now)?;
                self.open(now)
            }
            Ok(s) => Ok(Opened::Ready(s)),
            Err(Error::Damaged(why)) => {
                self.note_damage(&why, now);
                Ok(Opened::NeedsRecovery("El archivo de datos está dañado.".into()))
            }
            Err(e) => Err(e),
        }
    }

    /// Technical detail for whoever gives support; reception only sees the plain message.
    fn note_damage(&self, why: &str, now: Stamp) {
        use std::io::Write;
        let log = fs::OpenOptions::new().create(true).append(true).open(self.root.join("errores.log"));
        if let Ok(mut f) = log {
            let _ = writeln!(f, "{} damaged database: {why}", now.dmy_hm());
        }
    }

    /// Newest first.
    pub fn backups(&self) -> Result<Vec<PathBuf>> {
        list(&self.backups_dir())
    }

    /// Writes a consistent copy, verifies it, then gives it its final name.
    pub fn backup(&self, store: &Store, now: Stamp) -> Result<PathBuf> {
        let name = format!("{PREFIX}{}.db", now.local().format("%Y%m%d-%H%M%S"));
        let path = self.backups_dir().join(name);
        let tmp = path.with_extension("tmp");
        remove_if_exists(&tmp)?;
        let made = store
            .conn
            .execute("VACUUM INTO ?", [tmp.to_string_lossy()])
            .map_err(Error::from)
            .and_then(|_| open_checked(&tmp, OpenFlags::SQLITE_OPEN_READ_ONLY).map(drop))
            .and_then(|_| Ok(fs::OpenOptions::new().write(true).open(&tmp)?.sync_all()?))
            .and_then(|_| Ok(fs::rename(&tmp, &path)?));
        if let Err(e) = made {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        prune(&self.backups_dir())?;
        Ok(path)
    }

    /// Copies a backup to the second folder (a USB drive, for example). The folder must already exist.
    pub fn copy_to_extra(&self, backup: &Path, extra: &str) -> Result<()> {
        if extra.trim().is_empty() {
            return Ok(());
        }
        let dir = Path::new(extra.trim());
        if !dir.is_dir() {
            return Err(Error::invalid(format!("No se encontró la segunda carpeta de respaldo: {extra}")));
        }
        let (dest, tmp) = (dir.join(backup.file_name().unwrap_or_default()), dir.join("checalisto-copia.tmp"));
        fs::copy(backup, &tmp)?;
        open_checked(&tmp, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        fs::rename(&tmp, dest)?;
        prune(dir)
    }

    pub fn backup_due(&self, now: Stamp) -> Result<bool> {
        let last = self.backups()?.first().and_then(|p| taken_at(p));
        // Also due if the newest one is in the future, which means the clock moved.
        Ok(last.is_none_or(|t| (now.local() - t).num_seconds().abs() >= EVERY_SECS))
    }

    /// Replaces the current data with a backup. Needs an administrator of that backup.
    /// The caller must have dropped its `Store` first; the current file is kept under another name.
    pub fn restore(&self, backup: &Path, user: &str, password: &str, now: Stamp) -> Result<(Store, Admin)> {
        open_checked(backup, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let staged = self.root.join("restaurando.tmp");
        remove_if_exists(&staged)?;
        fs::copy(backup, &staged)?;
        let checked = (|| {
            let mut s = Store::open(&staged, |_| Ok(()))?;
            let admin = s.login(user, password, now)?;
            let name = backup.file_name().unwrap_or_default().to_string_lossy().into_owned();
            s.log(&admin.username, &format!("Restauró el respaldo {name}"), now)?;
            Ok(admin)
        })();
        let admin = match checked {
            Ok(a) => a,
            Err(e) => {
                let _ = fs::remove_file(&staged);
                return Err(e);
            }
        };
        self.set_aside("antes-de-restaurar", now)?;
        fs::rename(&staged, self.db())?;
        Ok((Store::open(&self.db(), |_| Ok(()))?, admin))
    }

    /// Renames the database and its journal. A stale journal next to a restored file would corrupt it.
    fn set_aside(&self, label: &str, now: Stamp) -> Result<()> {
        let stamp = now.local().format("%Y%m%d-%H%M%S");
        for suffix in ["", "-journal"] {
            let from = self.root.join(format!("{DB_NAME}{suffix}"));
            if from.try_exists()? {
                fs::rename(from, self.root.join(format!("{label}-{stamp}.db{suffix}")))?;
            }
        }
        Ok(())
    }
}

/// When a backup was made, from its name. None for files that are not ours.
pub fn taken_at(p: &Path) -> Option<NaiveDateTime> {
    let name = p.file_name()?.to_str()?;
    NaiveDateTime::parse_from_str(name, &format!("{PREFIX}%Y%m%d-%H%M%S.db")).ok()
}

fn list(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut v: Vec<PathBuf> =
        fs::read_dir(dir)?.filter_map(|e| Some(e.ok()?.path())).filter(|p| taken_at(p).is_some()).collect();
    v.sort();
    v.reverse();
    Ok(v)
}

fn prune(dir: &Path) -> Result<()> {
    let mut days = vec![];
    for (i, p) in list(dir)?.into_iter().enumerate() {
        let day = taken_at(&p).map(|t| t.date());
        let first_of_day = !days.contains(&day);
        if first_of_day {
            days.push(day);
        }
        if i >= KEEP_RECENT && (!first_of_day || days.len() > KEEP_DAYS) {
            fs::remove_file(p)?;
        }
    }
    Ok(())
}

fn remove_if_exists(p: &Path) -> Result<()> {
    match fs::remove_file(p) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}
