use crate::paths::Paths;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;
use std::time::SystemTime;
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

const FULL: u64 = 5 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Signed,
    Denied,
    TimedOut,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceNote {
    pub name: String,
    pub did: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    pub time: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<Outcome>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    // How many files, and the lines added and removed. The first few files are named, with their own lines.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed: Option<(u32, u32, u32)>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<(u32, u32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    // Where the repo is, so that the commit can be read again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub parent_unsigned: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<DeviceNote>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signed_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub batch: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

pub fn timestamp(now: u64) -> String {
    OffsetDateTime::from_unix_timestamp(now as i64).ok().and_then(|time| time.format(&Rfc3339).ok()).unwrap_or_default()
}

pub type Stamp = [Option<(SystemTime, u64)>; 2];

pub struct AuditLog {
    path: PathBuf,
    old: PathBuf,
    full: u64,
}

impl AuditLog {
    pub fn new(paths: &Paths) -> Self {
        Self { path: paths.activity_file(), old: paths.old_activity_file(), full: FULL }
    }

    pub fn append(&self, now: u64, record: Record) -> anyhow::Result<()> {
        let mut line = serde_json::to_vec(&Record { time: timestamp(now), ..record })?;
        line.push(b'\n');
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        if std::fs::metadata(&self.path).is_ok_and(|file| file.len() >= self.full) {
            let _ = std::fs::rename(&self.path, &self.old);
        }
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&self.path)?;
        file.write_all(&line)?;
        Ok(())
    }

    pub fn setting(&self, now: u64, name: &str, from: &str, to: &str) -> anyhow::Result<()> {
        self.append(
            now,
            Record {
                event: Some("setting".into()),
                name: Some(name.into()),
                from: Some(from.into()),
                to: Some(to.into()),
                ..Record::default()
            },
        )
    }

    pub fn event(&self, now: u64, event: &str, name: &str) -> anyhow::Result<()> {
        self.append(now, Record { event: Some(event.into()), name: Some(name.into()), ..Record::default() })
    }

    // Changes whenever something is written.
    pub fn stamp(&self) -> Stamp {
        [&self.path, &self.old].map(|path| {
            let file = std::fs::metadata(path).ok()?;
            Some((file.modified().ok()?, file.len()))
        })
    }

    pub fn recent(&self, limit: usize) -> Vec<Record> {
        let mut records = Vec::new();
        for path in [&self.path, &self.old] {
            if records.len() >= limit {
                break;
            }
            let Ok(bytes) = std::fs::read(path) else { continue };
            let text = String::from_utf8_lossy(&bytes);
            let found = text.lines().rev().filter_map(|line| serde_json::from_str(line).ok());
            records.extend(found.take(limit - records.len()));
        }
        records
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(full: u64) -> (tempfile::TempDir, AuditLog) {
        let dir = tempfile::tempdir().unwrap();
        let log = AuditLog { full, ..AuditLog::new(&Paths::in_dir(dir.path())) };
        (dir, log)
    }

    #[test]
    fn records_come_back_newest_first_and_damaged_lines_are_skipped() {
        let (_dir, log) = log(FULL);
        assert!(log.recent(5).is_empty());
        let signed = Record { outcome: Some(Outcome::Signed), subject: Some("One".into()), ..Record::default() };
        log.append(0, signed.clone()).unwrap();
        std::fs::OpenOptions::new().append(true).open(&log.path).unwrap().write_all(b"{ broken\n").unwrap();
        log.event(1, "linked", "My phone").unwrap();
        let recent = log.recent(5);
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].event.as_deref(), Some("linked"));
        assert_eq!(recent[1], Record { time: "1970-01-01T00:00:00Z".into(), ..signed });
        assert_eq!(log.recent(1).len(), 1);
    }

    #[test]
    fn a_full_file_is_put_aside_once_and_still_read() {
        let (dir, log) = log(300);
        for turn in 0..40 {
            log.event(turn, "linked", &format!("phone {turn}")).unwrap();
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2, "one current and one old");
        assert!(std::fs::metadata(&log.path).unwrap().len() < 500);
        let recent = log.recent(6);
        assert_eq!(recent[0].name.as_deref(), Some("phone 39"));
        assert_eq!(recent[5].name.as_deref(), Some("phone 34"));
    }
}
