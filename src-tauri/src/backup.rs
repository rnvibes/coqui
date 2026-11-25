//! Backups of vaults: a copy of the vault's file, encrypted with the same passphrase, made when the vault is opened
//! (before anything in it is brought up to date) and when it is closed, if it changed since the last one.
//!
//! They are kept in the app data folder, `backups/<hash of the vault's path>/`, each named by its UTC time. A copy is
//! checked before it counts, and only then are older ones let go, so a damaged vault never pushes out a good backup.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use jiff::{civil::DateTime, tz::TimeZone, Timestamp, Zoned};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager, Runtime};

const NAME: &str = "%Y%m%dT%H%M%S";
const ENDING: &str = ".vault.db";
/// How many are kept: the newest, then the last of each day and of each week that has one.
const NEWEST: usize = 3;
const DAYS: usize = 7;
const WEEKS: usize = 4;

/// What a folder of backups is of, and how the vault's file was when it was last copied.
#[derive(Serialize, Deserialize, Default, PartialEq)]
struct About {
    vault: String,
    len: u64,
    modified: u128,
}

#[derive(Serialize, Debug)]
pub struct Backup {
    pub file: String,
    /// When it was made, RFC 3339 in UTC.
    pub made: String,
    pub bytes: u64,
}

#[derive(Serialize, Debug)]
pub struct BackupSet {
    /// The vault's path, which need not be there any more.
    pub vault: String,
    pub folder: String,
    /// Newest first.
    pub backups: Vec<Backup>,
}

/// The folder all backups are in. The tests' own is theirs, never the user's.
pub fn root<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    if cfg!(test) {
        return Ok(std::env::temp_dir().join(format!("coqui-test-backups-{}", std::process::id())));
    }
    Ok(app.path().app_data_dir().map_err(|e| e.to_string())?.join("backups"))
}

fn folder_of(root: &Path, vault: &Path) -> PathBuf {
    let hash = Sha256::digest(vault.to_string_lossy().as_bytes());
    root.join(hash[..8].iter().map(|b| format!("{b:02x}")).collect::<String>())
}

fn about_now(vault: &Path) -> Result<About, String> {
    let meta = std::fs::metadata(vault).map_err(|e| e.to_string())?;
    let modified = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    Ok(About { vault: vault.to_string_lossy().into(), len: meta.len(), modified })
}

fn read_about(folder: &Path) -> Option<About> {
    serde_json::from_str(&std::fs::read_to_string(folder.join("about.json")).ok()?).ok()
}

fn time_of(file: &Path) -> Option<DateTime> {
    DateTime::strptime(NAME, file.file_name()?.to_str()?.strip_suffix(ENDING)?).ok()
}

/// The backups in a folder, newest first. Anything not named as one is not ours.
fn backups_in(folder: &Path) -> Vec<(DateTime, PathBuf)> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
    let mut found: Vec<_> = files.filter_map(|p| Some((time_of(&p)?, p))).collect();
    found.sort_by(|a, b| b.cmp(a));
    found
}

/// Which of these times, newest first, are kept.
fn kept(times: &[DateTime], zone: &TimeZone) -> Vec<bool> {
    let days: Vec<_> = times.iter().map(|t| t.to_zoned(TimeZone::UTC).map_or(t.date(), |z| z.with_time_zone(zone.clone()).date())).collect();
    let mut keep: Vec<bool> = (0..times.len()).map(|i| i < NEWEST).collect();
    let (mut day, mut week) = (Vec::new(), Vec::new());
    for (i, date) in days.iter().enumerate() {
        let iso = date.iso_week_date();
        let this_week = (iso.year(), iso.week());
        if !day.contains(date) && day.len() < DAYS {
            day.push(*date);
            keep[i] = true;
        }
        if !week.contains(&this_week) && week.len() < WEEKS {
            week.push(this_week);
            keep[i] = true;
        }
    }
    keep
}

/// Back up the vault `conn` has open, if it changed since its last backup. Whether one was made.
pub fn back_up(conn: &Connection, vault: &Path, root: &Path) -> Result<bool, String> {
    back_up_at(conn, vault, root, Timestamp::now().to_zoned(TimeZone::UTC))
}

fn back_up_at(conn: &Connection, vault: &Path, root: &Path, now: Zoned) -> Result<bool, String> {
    // what is in the write-ahead log goes into the file first, so that the file's time and size say whether it changed
    let _ = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    let folder = folder_of(root, vault);
    let about = about_now(vault)?;
    let before = backups_in(&folder);
    if !before.is_empty() && read_about(&folder).as_ref() == Some(&about) {
        return Ok(false);
    }
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let file = folder.join(format!("{}{ENDING}", now.strftime(NAME)));
    if file.exists() {
        return Ok(false); // one was made within this second; what changed since waits for the next
    }
    let half = folder.join("unfinished");
    let _ = std::fs::remove_file(&half);
    let made = copy_checked(conn, &half).and_then(|_| {
        std::fs::File::open(&half).and_then(|f| f.sync_all()).map_err(|e| e.to_string())?;
        std::fs::rename(&half, &file).map_err(|e| e.to_string())
    });
    if let Err(e) = made {
        let _ = std::fs::remove_file(&half);
        return Err(e);
    }
    let text = serde_json::to_string_pretty(&about).map_err(|e| e.to_string())?;
    std::fs::write(folder.join("about.json"), text).map_err(|e| e.to_string())?;

    let all = backups_in(&folder);
    let times: Vec<_> = all.iter().map(|(t, _)| *t).collect();
    for ((_, old), keep) in all.iter().zip(kept(&times, &TimeZone::system())) {
        if !keep {
            let _ = std::fs::remove_file(old);
        }
    }
    Ok(true)
}

/// Copy the vault, encrypted with its own key, and read the copy through.
fn copy_checked(conn: &Connection, to: &Path) -> Result<(), String> {
    let err = |e: rusqlite::Error| e.to_string();
    let target = to.to_string_lossy();
    conn.execute("VACUUM INTO ?1", [&target]).map_err(err)?;
    conn.execute("ATTACH DATABASE ?1 AS copied", [&target]).map_err(err)?;
    // every page is as it was encrypted, and what is in them fits together
    let sealed = conn.prepare("PRAGMA copied.cipher_integrity_check").and_then(|mut s| s.query_map([], |r| r.get::<_, String>(0))?.next().transpose()).map_err(err);
    let checked = conn.query_row("PRAGMA copied.integrity_check(1)", [], |r| r.get::<_, String>(0)).map_err(err);
    let detached = conn.execute_batch("DETACH DATABASE copied").map_err(err);
    let (sealed, said) = (sealed?, checked?);
    detached?;
    if let Some(page) = sealed {
        return Err(format!("the copy did not check out: {page}"));
    }
    if said != "ok" {
        return Err(format!("the copy did not check out: {said}"));
    }
    Ok(())
}

/// Every vault's backups, by the vault's path.
pub fn all(root: &Path) -> Vec<BackupSet> {
    let folders = std::fs::read_dir(root).into_iter().flatten().flatten().map(|e| e.path());
    let mut sets: Vec<BackupSet> = folders
        .filter_map(|folder| {
            let vault = read_about(&folder)?.vault;
            let backups: Vec<Backup> = backups_in(&folder)
                .into_iter()
                .map(|(at, file)| Backup { made: format!("{at}Z"), bytes: std::fs::metadata(&file).map_or(0, |m| m.len()), file: file.to_string_lossy().into() })
                .collect();
            (!backups.is_empty()).then(|| BackupSet { vault, folder: folder.to_string_lossy().into(), backups })
        })
        .collect();
    sets.sort_by(|a, b| a.vault.cmp(&b.vault));
    sets
}

/// Copy a backup to a new file, which is then a vault like any other. Nothing is written over.
pub fn restore(root: &Path, file: &Path, to: &Path) -> Result<(), String> {
    if !all(root).iter().any(|s| s.backups.iter().any(|b| Path::new(&b.file) == file)) {
        return Err("that is not a backup".into());
    }
    if to.exists() {
        return Err("a file already exists there".into());
    }
    // what SQLite keeps beside a file that is gone would be taken for the new one's
    for end in ["-wal", "-shm", "-journal"] {
        let mut side = to.as_os_str().to_owned();
        side.push(end);
        if Path::new(&side).exists() {
            return Err("the remains of another vault are there (a -wal, -shm or -journal file); choose another name".into());
        }
    }
    std::fs::copy(file, to).map(|_| ()).map_err(|e| {
        let _ = std::fs::remove_file(to);
        e.to_string()
    })
}

/// Delete every backup of one vault.
pub fn forget(root: &Path, vault: &str) -> Result<(), String> {
    let set = all(root).into_iter().find(|s| s.vault == vault).ok_or("that vault has no backups")?;
    for b in &set.backups {
        std::fs::remove_file(&b.file).map_err(|e| e.to_string())?;
    }
    let folder = Path::new(&set.folder);
    let _ = std::fs::remove_file(folder.join("about.json"));
    let _ = std::fs::remove_dir(folder); // only if nothing else is in it
    Ok(())
}

#[tauri::command]
pub fn list_backups<R: Runtime>(app: AppHandle<R>) -> Result<Vec<BackupSet>, String> {
    Ok(all(&root(&app)?))
}

/// Restore a backup as a new vault file and put it on the list of vaults.
#[tauri::command]
pub fn restore_backup<R: Runtime>(app: AppHandle<R>, file: String, to: String) -> Result<(), String> {
    restore(&root(&app)?, Path::new(&file), Path::new(&to))?;
    crate::vault::remember(&app, Path::new(&to))
}

#[tauri::command]
pub fn delete_backups<R: Runtime>(app: AppHandle<R>, vault: String) -> Result<(), String> {
    forget(&root(&app)?, &vault)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    struct Place(PathBuf);
    impl Place {
        fn new(name: &str) -> Place {
            let dir = std::env::temp_dir().join(format!("coqui-backup-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Place(dir)
        }
        fn vault(&self) -> PathBuf {
            self.0.join("v.vault.db")
        }
        fn root(&self) -> PathBuf {
            self.0.join("backups")
        }
        fn open(&self) -> Connection {
            if !self.vault().exists() {
                db::export_encrypted(&db::open_scratch().unwrap(), &self.vault(), "pass phrase").unwrap();
            }
            db::open_vault(&self.vault(), "pass phrase").unwrap()
        }
    }
    impl Drop for Place {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn at(text: &str) -> Zoned {
        text.parse::<DateTime>().unwrap().to_zoned(TimeZone::UTC).unwrap()
    }
    fn add(conn: &Connection, id: &str) {
        conn.execute("INSERT INTO notes (id, title, content, created, modified) VALUES (?1, ?1, 'secret text', '', '')", [id]).unwrap();
    }
    fn titles(conn: &Connection) -> i64 {
        conn.query_row("SELECT count(*) FROM notes", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn a_backup_is_the_vault_under_its_own_passphrase_and_is_restored_to_a_new_file() {
        let p = Place::new("restore");
        let conn = p.open();
        add(&conn, "a"); // still in the write-ahead log
        assert!(back_up(&conn, &p.vault(), &p.root()).unwrap());
        add(&conn, "b");
        let sets = all(&p.root());
        assert_eq!((sets.len(), sets[0].backups.len(), sets[0].vault.as_str()), (1, 1, p.vault().to_str().unwrap()));
        let file = PathBuf::from(&sets[0].backups[0].file);
        let bytes = std::fs::read(&file).unwrap();
        assert!(!bytes.starts_with(b"SQLite format 3") && !bytes.windows(11).any(|w| w == b"secret text"), "encrypted");

        let to = p.0.join("restored.vault.db");
        restore(&p.root(), &file, &to).unwrap();
        assert!(db::open_vault(&to, "wrong").is_err());
        assert_eq!(titles(&db::open_vault(&to, "pass phrase").unwrap()), 1);
        assert_eq!(titles(&conn), 2, "the vault itself is as it was");
        assert!(restore(&p.root(), &file, &to).unwrap_err().contains("already exists"));
        assert!(restore(&p.root(), &p.vault(), &p.0.join("x")).is_err(), "only a backup is restored");
        let x = p.0.join("y");
        std::fs::write(p.0.join("y-wal"), "old").unwrap();
        assert!(restore(&p.root(), &file, &x).is_err() && !x.exists());
    }

    #[test]
    fn a_vault_that_did_not_change_is_not_copied_again() {
        let p = Place::new("same");
        let conn = p.open();
        add(&conn, "a");
        assert!(back_up_at(&conn, &p.vault(), &p.root(), at("2026-11-24T10:00:00")).unwrap());
        assert!(!back_up_at(&conn, &p.vault(), &p.root(), at("2026-11-24T11:00:00")).unwrap());
        drop(conn);
        let conn = db::open_keyed(&p.vault(), "pass phrase").unwrap();
        assert!(!back_up_at(&conn, &p.vault(), &p.root(), at("2026-11-24T12:00:00")).unwrap(), "closing and opening is no change");
        add(&conn, "b");
        assert!(back_up_at(&conn, &p.vault(), &p.root(), at("2026-11-24T13:00:00")).unwrap());
        assert_eq!(all(&p.root())[0].backups.len(), 2);
    }

    #[test]
    fn a_damaged_vault_gives_an_error_and_keeps_every_backup() {
        let p = Place::new("damaged");
        let conn = p.open();
        for i in 0..2000 {
            add(&conn, &format!("n{i}"));
        }
        assert!(back_up_at(&conn, &p.vault(), &p.root(), at("2026-11-20T10:00:00")).unwrap());
        drop(conn);
        let mut bytes = std::fs::read(p.vault()).unwrap();
        let middle = bytes.len() / 2;
        for b in &mut bytes[middle..middle + 8192] {
            *b ^= 0x55;
        }
        std::fs::write(p.vault(), bytes).unwrap();
        let conn = db::open_keyed(&p.vault(), "pass phrase").unwrap();
        assert!(back_up_at(&conn, &p.vault(), &p.root(), at("2026-11-21T10:00:00")).is_err());
        let sets = all(&p.root());
        assert_eq!(sets[0].backups.len(), 1);
        let names: Vec<_> = std::fs::read_dir(&sets[0].folder).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(names.len(), 2, "no half copy is left: {names:?}");
        let to = p.0.join("good.vault.db");
        restore(&p.root(), Path::new(&sets[0].backups[0].file), &to).unwrap();
        assert_eq!(titles(&db::open_vault(&to, "pass phrase").unwrap()), 2000);
    }

    #[test]
    fn the_newest_the_last_of_each_day_and_of_each_week_are_kept() {
        let mut times = Vec::new();
        let mut t: DateTime = "2026-11-24T20:00:00".parse().unwrap();
        for _ in 0..240 {
            times.push(t); // four a day for sixty days
            t = t.checked_sub(jiff::Span::new().hours(6)).unwrap();
        }
        let keep = kept(&times, &TimeZone::UTC);
        let left: Vec<String> = times.iter().zip(&keep).filter(|(_, k)| **k).map(|(t, _)| t.strftime("%m-%d %H").to_string()).collect();
        assert_eq!(left, ["11-24 20", "11-24 14", "11-24 08", "11-23 20", "11-22 20", "11-21 20", "11-20 20", "11-19 20", "11-18 20", "11-15 20", "11-08 20"]);
    }

    #[test]
    fn letting_go_of_a_vaults_backups_leaves_other_files_alone() {
        let p = Place::new("forget");
        let conn = p.open();
        back_up(&conn, &p.vault(), &p.root()).unwrap();
        let folder = PathBuf::from(&all(&p.root())[0].folder);
        std::fs::write(folder.join("mine.txt"), "x").unwrap();
        forget(&p.root(), p.vault().to_str().unwrap()).unwrap();
        assert!(all(&p.root()).is_empty() && folder.join("mine.txt").exists() && p.vault().exists());
    }
}
