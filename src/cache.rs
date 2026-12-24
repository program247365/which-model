//! One JSON file per source in the cache folder, plus small state files.

use crate::sources::Payload;
use anyhow::{Context, Result};
use jiff::Timestamp;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::fs::{self, File};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

/// Bump when a parser or a stored type changes: older entries are refetched.
const SCHEMA: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub(crate) schema: u32,
    /// Last time the source was confirmed good.
    pub fetched_at: Option<Timestamp>,
    pub attempted_at: Timestamp,
    pub error: Option<String>,
    pub etag: Option<String>,
    /// Rows in the last good fetch, before merging with older ones.
    pub parsed_count: usize,
    pub payload: Option<Payload>,
}

impl Entry {
    pub fn new(attempted_at: Timestamp) -> Entry {
        Entry {
            schema: SCHEMA,
            fetched_at: None,
            attempted_at,
            error: None,
            etag: None,
            parsed_count: 0,
            payload: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Cache {
    pub dir: PathBuf,
}

impl Cache {
    pub fn new(dir: PathBuf) -> Cache {
        Cache { dir }
    }

    /// A missing, damaged or outdated file is simply not there: it gets refetched.
    pub fn load(&self, id: &str) -> Option<Entry> {
        self.read_state::<Entry>(id).filter(|e| e.schema == SCHEMA)
    }

    pub fn store(&self, id: &str, entry: &Entry) -> Result<()> {
        self.write_state(id, entry)
    }

    /// State that isn't a source: first sightings, notified events, scans.
    pub fn read_state<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        serde_json::from_slice(&fs::read(self.dir.join(format!("{name}.json"))).ok()?).ok()
    }

    pub fn write_state<T: Serialize>(&self, name: &str, value: &T) -> Result<()> {
        static WRITES: AtomicU32 = AtomicU32::new(0);
        fs::create_dir_all(&self.dir)
            .with_context(|| format!("can't create {}", self.dir.display()))?;
        let unique = format!(
            ".{name}.{}.{}",
            std::process::id(),
            WRITES.fetch_add(1, Ordering::Relaxed)
        );
        let temp = self.dir.join(unique);
        fs::write(&temp, serde_json::to_vec(value)?)?;
        fs::rename(&temp, self.dir.join(format!("{name}.json")))?;
        Ok(())
    }

    /// Held while state files are read, changed and written back.
    pub fn lock(&self) -> Result<File> {
        fs::create_dir_all(&self.dir)?;
        let file = File::create(self.dir.join(".lock")).context("cache lock")?;
        file.lock()?;
        Ok(file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::ScoreSet;

    fn cache() -> (tempfile::TempDir, Cache) {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path().join("made/on/demand"));
        (dir, cache)
    }

    fn entry() -> Entry {
        Entry {
            payload: Some(Payload::Scores(ScoreSet::default())),
            ..Entry::new("2026-12-23T10:00:00Z".parse().unwrap())
        }
    }

    #[test]
    fn round_trips_and_leaves_no_temp_files() {
        let (_dir, cache) = cache();
        cache.store("eci", &entry()).unwrap();
        cache.store("eci", &entry()).unwrap();
        assert_eq!(cache.load("eci"), Some(entry()));
        let files: Vec<_> = fs::read_dir(&cache.dir)
            .unwrap()
            .map(|f| f.unwrap().file_name())
            .collect();
        assert_eq!(files, ["eci.json"]);
    }

    #[test]
    fn a_truncated_file_is_absent() {
        let (_dir, cache) = cache();
        cache.store("eci", &entry()).unwrap();
        let path = cache.dir.join("eci.json");
        let bytes = fs::read(&path).unwrap();
        fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
        assert_eq!(cache.load("eci"), None);
        assert_eq!(cache.load("never"), None);
    }

    #[test]
    fn another_schema_is_absent() {
        let (_dir, cache) = cache();
        let old = Entry {
            schema: SCHEMA + 1,
            ..entry()
        };
        cache.store("eci", &old).unwrap();
        assert!(cache.dir.join("eci.json").exists());
        assert_eq!(cache.load("eci"), None);
    }

    #[test]
    fn state_round_trips() {
        let (_dir, cache) = cache();
        cache.write_state("seen", &vec![1, 2]).unwrap();
        assert_eq!(cache.read_state::<Vec<i32>>("seen"), Some(vec![1, 2]));
        assert_eq!(cache.read_state::<Vec<i32>>("other"), None);
    }
}
