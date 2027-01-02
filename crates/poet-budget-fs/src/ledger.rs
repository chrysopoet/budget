//! The ledger of permits as a folder of files, shared by every process on the machine.

use std::collections::hash_map::RandomState;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::hash::{BuildHasher, Hasher};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use poet_budget::{
    Class, Consumer, Cost, Entry, Error, Hold, Holder, Ledger, NewPermit, PermitId, Record,
    Selection, Session,
};
use serde_json::{json, Value as Json};

/// How long a transaction waits for another to end before it gives up with
/// [`Error::LedgerBusy`].
pub const WAIT: Duration = Duration::from_secs(5);

/// How long a transaction sleeps between two tries of the ledger's lock.
const RETRY: Duration = Duration::from_millis(1);

/// The ledger of permits in a folder. Every process that opens the same folder shares it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileLedger {
    dir: PathBuf,
}

impl FileLedger {
    /// The ledger in this folder. It is made, readable by its owner only, at the first transaction.
    pub fn at(dir: impl Into<PathBuf>) -> FileLedger {
        FileLedger { dir: dir.into() }
    }

    /// The folder.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn permits(&self) -> PathBuf {
        self.dir.join("permits")
    }
}

impl Ledger for FileLedger {
    type Hold = FileHold;
    type Session<'a> = FileSession;

    fn begin(&self) -> Result<FileSession, Error> {
        let permits = self.permits();
        create_private_dir(&permits).map_err(|e| Error::unusable(permits.display(), e))?;
        let path = self.dir.join("lock");
        let file = open_private(&path, false).map_err(|e| Error::unusable(path.display(), e))?;
        let start = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(TryLockError::WouldBlock) if start.elapsed() < WAIT => {
                    std::thread::sleep(RETRY)
                }
                Err(TryLockError::WouldBlock) => return Err(Error::LedgerBusy),
                Err(TryLockError::Error(e)) => return Err(Error::unusable(path.display(), e)),
            }
        }
        Ok(FileSession {
            ledger: self.clone(),
            permits,
            _lock: file,
            max_seq: None,
        })
    }
}

/// A transaction on a [`FileLedger`]: it holds the ledger's lock until it is dropped.
#[derive(Debug)]
pub struct FileSession {
    ledger: FileLedger,
    permits: PathBuf,
    _lock: File,
    max_seq: Option<u64>,
}

impl FileSession {
    fn json_path(&self, id: &str) -> PathBuf {
        self.permits.join(format!("{id}.json"))
    }

    fn lock_path(&self, id: &str) -> PathBuf {
        self.permits.join(format!("{id}.lock"))
    }

    /// Every permit, oldest first, with the names of the lock files found. Removes the temporary
    /// files of writers that died: every write happens under the ledger's lock, so none is in use.
    fn read(&mut self) -> Result<(Vec<Record>, Vec<String>), Error> {
        let (records, locks) = self.scan(None)?;
        self.max_seq = Some(records.last().map_or(0, |last| last.seq));
        Ok((records, locks))
    }

    fn scan(
        &self,
        mut refused: Option<&mut Vec<(String, u64)>>,
    ) -> Result<(Vec<Record>, Vec<String>), Error> {
        let unusable = |e: io::Error| Error::unusable(self.permits.display(), e);
        let mut records = Vec::new();
        let mut locks = Vec::new();
        for item in fs::read_dir(&self.permits).map_err(unusable)? {
            let path = item.map_err(unusable)?.path();
            let Some(name) = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_string)
            else {
                continue;
            };
            if name.ends_with(".tmp") && refused.is_none() {
                let _ = fs::remove_file(&path);
            } else if let Some(stem) = name.strip_suffix(".json") {
                // Bytes that are not text are a corrupt record, which `clear` removes, not a
                // file the system cannot read.
                let bytes = fs::read(&path).map_err(|e| Error::unusable(path.display(), e))?;
                let record = std::str::from_utf8(&bytes)
                    .map_err(|e| e.to_string())
                    .and_then(|text| from_json(text, stem))
                    .map_err(|detail| Error::LedgerCorrupt {
                        path: path.display().to_string(),
                        detail,
                    });
                match (record, refused.as_deref_mut()) {
                    (Ok(record), _) => records.push(record),
                    (Err(error), None) => return Err(error),
                    (Err(_), Some(bad)) => {
                        let mut marker = std::collections::hash_map::DefaultHasher::new();
                        marker.write(&bytes);
                        bad.push((name, marker.finish()));
                    }
                }
            } else if let Some(stem) = name.strip_suffix(".lock") {
                locks.push(stem.to_string());
            }
        }
        records.sort_by_key(|record| record.seq);
        Ok((records, locks))
    }

    fn next_seq(&mut self) -> Result<u64, Error> {
        let current = match self.max_seq {
            Some(max) => max,
            None => {
                let (records, _) = self.read()?;
                records.last().map_or(0, |last| last.seq)
            }
        };
        current
            .checked_add(1)
            .ok_or_else(|| Error::unusable(self.permits.display(), "permit sequence overflow"))
    }

    fn write(&mut self, record: &Record) -> Result<(), Error> {
        let path = self.json_path(record.id.as_str());
        let tmp = self.permits.join(format!("{}.json.tmp", record.id));
        let text = to_json(record).to_string();
        let written = open_private(&tmp, true)
            .and_then(|mut file| file.write_all(text.as_bytes()))
            .and_then(|()| fs::rename(&tmp, &path));
        written.map_err(|e| {
            let _ = fs::remove_file(&tmp);
            Error::unusable(path.display(), e)
        })?;
        self.max_seq = Some(self.max_seq.map_or(record.seq, |max| max.max(record.seq)));
        Ok(())
    }

    fn make(&mut self, permit: NewPermit, id: PermitId) -> Result<Record, Error> {
        Ok(Record {
            id,
            volume: permit.volume,
            consumer: permit.consumer,
            class: permit.class,
            cost: permit.cost,
            holder: permit.holder,
            seq: self.next_seq()?,
        })
    }
}

impl Session for FileSession {
    type Hold = FileHold;

    fn inspect(&mut self) -> Result<Selection, Error> {
        let mut unreadable = Vec::new();
        let (records, _) = self.scan(Some(&mut unreadable))?;
        unreadable.sort();
        let mut entries = Vec::new();
        for record in records {
            let lock_held = matches!(record.holder, Holder::Lock { .. })
                && lock_is_held(&self.lock_path(record.id.as_str()))?;
            entries.push(Entry { record, lock_held });
        }
        Ok(Selection {
            entries,
            unreadable,
        })
    }

    fn entries(&mut self) -> Result<Vec<Entry>, Error> {
        let (records, locks) = self.read()?;
        // A lock file without its permit, that no process holds, is left by a release cut short.
        for stem in locks {
            if !records.iter().any(|record| record.id.as_str() == stem) {
                let path = self.lock_path(&stem);
                if !lock_is_held(&path)? {
                    let _ = fs::remove_file(&path);
                }
            }
        }
        records
            .into_iter()
            .map(|record| {
                let lock_held = match record.holder {
                    Holder::Lock { .. } => lock_is_held(&self.lock_path(record.id.as_str()))?,
                    Holder::Process { .. } => false,
                };
                Ok(Entry { record, lock_held })
            })
            .collect()
    }

    fn hold(&mut self, permit: NewPermit) -> Result<(Record, FileHold), Error> {
        // The lock file is made and locked before the permit is written, so no one ever sees the
        // permit without its holder.
        let (id, file) = loop {
            let id = fresh_id();
            let path = self.lock_path(id.as_str());
            match open_private(&path, true) {
                Ok(file) => break (id, file),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(Error::unusable(path.display(), e)),
            }
        };
        let lock_path = self.lock_path(id.as_str());
        let locked = file.try_lock().map_err(|e| match e {
            TryLockError::Error(e) => Error::unusable(lock_path.display(), e),
            TryLockError::WouldBlock => {
                Error::unusable(lock_path.display(), "a new lock file is locked already")
            }
        });
        let written = locked.and_then(|()| {
            let record = self.make(permit, id.clone())?;
            self.write(&record)?;
            Ok(record)
        });
        match written {
            Ok(record) => Ok((
                record,
                FileHold {
                    ledger: self.ledger.clone(),
                    id,
                    file: Some(file),
                },
            )),
            Err(error) => {
                drop(file);
                let _ = fs::remove_file(&lock_path);
                Err(error)
            }
        }
    }

    fn record(&mut self, permit: NewPermit) -> Result<Record, Error> {
        let id = loop {
            let id = fresh_id();
            if !self.json_path(id.as_str()).exists() && !self.lock_path(id.as_str()).exists() {
                break id;
            }
        };
        let record = self.make(permit, id)?;
        self.write(&record)?;
        Ok(record)
    }

    fn remove(&mut self, id: &PermitId) -> Result<bool, Error> {
        let path = self.json_path(id.as_str());
        let found = match fs::remove_file(&path) {
            Ok(()) => true,
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(e) => return Err(Error::unusable(path.display(), e)),
        };
        // On Windows a lock file stays while its holder keeps it open; the next transaction removes
        // it once it is free.
        let _ = fs::remove_file(self.lock_path(id.as_str()));
        Ok(found)
    }

    fn clear(&mut self) -> Result<usize, Error> {
        self.max_seq = None;
        let unusable = |e: io::Error| Error::unusable(self.permits.display(), e);
        let mut count = 0;
        for item in fs::read_dir(&self.permits).map_err(unusable)? {
            let path = item.map_err(unusable)?.path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name.ends_with(".json") {
                fs::remove_file(&path).map_err(|e| Error::unusable(path.display(), e))?;
                count += 1;
            } else if name.ends_with(".lock") || name.ends_with(".tmp") {
                // A lock file held open on Windows stays until its holder lets go; `entries` removes
                // it then.
                let _ = fs::remove_file(&path);
            }
        }
        self.max_seq = Some(0);
        Ok(count)
    }
}

/// The lock of a permit in a [`FileLedger`], kept open by the holding process.
#[derive(Debug)]
pub struct FileHold {
    ledger: FileLedger,
    id: PermitId,
    file: Option<File>,
}

impl Hold for FileHold {
    fn release(mut self) -> Result<(), Error> {
        let mut session = self.ledger.begin()?;
        // Release the permit lock while holding the ledger transaction lock so `session.remove`
        // deletes both `.json` and `.lock` in a single pass (including on Windows).
        drop(self.file.take());
        session.remove(&self.id)?;
        Ok(())
    }
}

/// Whether a process holds the lock of this file. A missing file is not held.
fn lock_is_held(path: &Path) -> Result<bool, Error> {
    let file = match OpenOptions::new().read(true).open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(Error::unusable(path.display(), e)),
    };
    match file.try_lock() {
        Ok(()) => Ok(false),
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(e)) => Err(Error::unusable(path.display(), e)),
    }
}

/// A fresh permit id: 13 base-36 digits of a hash of the time, the process and a counter, keyed at
/// random. An id already in use is never taken: the caller checks and draws again.
fn fresh_id() -> PermitId {
    static DRAWN: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u128(nanos);
    hasher.write_u32(std::process::id());
    hasher.write_u64(DRAWN.fetch_add(1, Ordering::Relaxed));
    let mut n = hasher.finish();
    let mut digits = [b'0'; 13];
    for digit in digits.iter_mut().rev() {
        *digit = b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % 36) as usize];
        n /= 36;
    }
    PermitId::parse(std::str::from_utf8(&digits).expect("ASCII digits")).expect("a valid id")
}

fn create_private_dir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

/// Opens a file for reading and writing, readable by its owner only. `new` refuses one that exists.
fn open_private(path: &Path, new: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    if new {
        options.create_new(true);
    } else {
        options.create(true).truncate(false);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

fn to_json(record: &Record) -> Json {
    let holder = match record.holder {
        Holder::Lock { pid } => json!({ "kind": "lock", "pid": pid }),
        Holder::Process { pid, started } => {
            json!({ "kind": "process", "pid": pid, "started": started })
        }
    };
    json!({
        "id": record.id.as_str(),
        "consumer": record.consumer.as_str(),
        "class": record.class.as_str(),
        "memory": record.cost.memory,
        "disk": record.cost.disk,
        "volume": record.volume,
        "holder": holder,
        "seq": record.seq,
    })
}

fn from_json(text: &str, stem: &str) -> Result<Record, String> {
    let value: Json = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let text_of = |v: &Json, key: &str| {
        v[key]
            .as_str()
            .map(str::to_string)
            .ok_or(format!("'{key}' is not text"))
    };
    let number_of = |v: &Json, key: &str| v[key].as_u64().ok_or(format!("'{key}' is not a number"));
    let id = text_of(&value, "id")?;
    if id != stem {
        return Err(format!("its id '{id}' is not its file name"));
    }
    let holder = &value["holder"];
    let pid = u32::try_from(number_of(holder, "pid")?).map_err(|e| e.to_string())?;
    let holder = match text_of(holder, "kind")?.as_str() {
        "lock" => Holder::Lock { pid },
        "process" => Holder::Process {
            pid,
            started: number_of(holder, "started")?,
        },
        other => return Err(format!("'{other}' is not a kind of holder")),
    };
    Ok(Record {
        volume: match value.get("volume") {
            Some(Json::Null) => None,
            Some(_) => Some(number_of(&value, "volume")?),
            None => return Err("'volume' is missing".to_string()),
        },
        id: PermitId::parse(&id).map_err(|e| e.to_string())?,
        consumer: Consumer::parse(&text_of(&value, "consumer")?).map_err(|e| e.to_string())?,
        class: Class::parse(&text_of(&value, "class")?).map_err(|e| e.to_string())?,
        cost: Cost::new(number_of(&value, "memory")?, number_of(&value, "disk")?),
        holder,
        seq: number_of(&value, "seq")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_reads_back_as_it_was_written() {
        for holder in [
            Holder::Lock { pid: 4 },
            Holder::Process {
                pid: 9,
                started: 1_700_000_000_000_000,
            },
        ] {
            for volume in [Some(19), None] {
                let record = Record {
                    volume,
                    id: PermitId::parse("abc123").unwrap(),
                    consumer: Consumer::parse("indexer").unwrap(),
                    class: Class::Speculative,
                    cost: Cost::new(1 << 30, 5),
                    holder,
                    seq: 12,
                };
                let text = to_json(&record).to_string();
                assert_eq!(from_json(&text, "abc123"), Ok(record.clone()));
                assert!(
                    from_json(&text, "other").is_err(),
                    "the id must be the file name"
                );
                let mut missing = to_json(&record);
                missing.as_object_mut().unwrap().remove("volume");
                assert!(
                    from_json(&missing.to_string(), "abc123").is_err(),
                    "a missing volume key must be refused"
                );
                missing["volume"] = json!("broken");
                assert!(from_json(&missing.to_string(), "abc123").is_err());
            }
        }
        assert!(from_json("{", "a").is_err());
        assert!(from_json(r#"{"id":"a"}"#, "a").is_err());
    }

    #[test]
    fn fresh_ids_are_valid_and_differ() {
        let a = fresh_id();
        let b = fresh_id();
        assert_ne!(a, b);
        assert_eq!(a.as_str().len(), 13);
    }
}
