// New versions are the releases on GitHub. The file has to be the one GitHub names there.
use anyhow::{bail, ensure, Context, Result};
use nod_protocol::hex;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
pub const SETUP: &str =
    if cfg!(target_arch = "aarch64") { "Nod-windows-arm64-setup.exe" } else { "Nod-windows-x64-setup.exe" };
const LARGEST: u64 = 200 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub size: u64,
    pub sha256: String,
}

impl Release {
    pub fn file_name(version: &str) -> String {
        format!("Nod-{version}-setup.exe")
    }
}

pub struct Releases {
    agent: ureq::Agent,
    api: String,
    site: String,
}

fn number(version: &str) -> Option<[u32; 3]> {
    let parts: Option<Vec<u32>> = version.split('.').map(|part| part.parse().ok()).collect();
    parts?.try_into().ok()
}

fn newer(answer: &Value, than: &str) -> Option<Release> {
    let version = number(answer["tag_name"].as_str()?.strip_prefix('v')?)?;
    if version <= number(than)? {
        return None;
    }
    let file = answer["assets"].as_array()?.iter().find(|file| file["name"] == SETUP)?;
    let sha256 = file["digest"].as_str()?.strip_prefix("sha256:")?.to_ascii_lowercase();
    let size = file["size"].as_u64().filter(|size| *size <= LARGEST)?;
    Some(Release { version: version.map(|part| part.to_string()).join("."), size, sha256 })
}

impl Releases {
    pub fn nod() -> Self {
        // Debug builds can look elsewhere, to try an update.
        match std::env::var("NOD_RELEASES") {
            Ok(site) if cfg!(debug_assertions) => Self::at(&site, &site),
            _ => Self::at(&REPOSITORY.replace("https://github.com/", "https://api.github.com/repos/"), REPOSITORY),
        }
    }

    pub fn at(api: &str, site: &str) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(5))
            .timeout_read(Duration::from_secs(20))
            .https_only(api.starts_with("https:"))
            .user_agent("Nod")
            .build();
        Self { agent, api: api.into(), site: site.into() }
    }

    pub fn newer(&self, than: &str) -> Result<Option<Release>> {
        let request = self.agent.get(&format!("{}/releases/latest", self.api));
        match request.set("Accept", "application/vnd.github+json").call() {
            Ok(answer) => Ok(newer(&serde_json::from_str(&answer.into_string()?)?, than)),
            Err(ureq::Error::Status(404, _)) => Ok(None),
            Err(ureq::Error::Status(code, _)) => bail!("GitHub answered {code}"),
            Err(ureq::Error::Transport(_)) => bail!("GitHub could not be reached"),
        }
    }

    pub fn fetch(&self, release: &Release, folder: &Path, mut percent: impl FnMut(u8)) -> Result<PathBuf> {
        let url = format!("{}/releases/download/v{}/{SETUP}", self.site, release.version);
        let answer = self.agent.get(&url).call().ok().context("The download did not start")?;
        std::fs::create_dir_all(folder)?;
        let path = folder.join(Release::file_name(&release.version));
        let got = save(answer.into_reader(), &path, release.size, &mut percent);
        let whole = got.as_ref().is_ok_and(|sha256| *sha256 == release.sha256);
        if !whole {
            let _ = std::fs::remove_file(&path);
        }
        got.context("The download broke off")?;
        ensure!(whole, "The download is not the file GitHub names");
        Ok(path)
    }
}

fn save(from: impl Read, path: &Path, size: u64, percent: &mut impl FnMut(u8)) -> Result<String> {
    let (mut from, mut file, mut hash) = (from.take(size + 1), File::create(path)?, Sha256::new());
    let (mut buffer, mut done) = (vec![0; 64 * 1024], 0u64);
    loop {
        let count = from.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        file.write_all(&buffer[..count])?;
        hash.update(&buffer[..count]);
        done += count as u64;
        percent((done * 100 / size.max(1)).min(100) as u8);
    }
    ensure!(done >= size, "{done} of {size} bytes came");
    Ok(hex(&hash.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::FakeReleases;

    #[test]
    fn only_a_later_version_counts() {
        let fake = FakeReleases::start();
        let releases = fake.client();
        assert_eq!(releases.newer("0.1.0").unwrap(), None, "nothing is published");
        fake.publish("0.10.0", b"setup");
        for (mine, newer) in [("0.9.0", true), ("0.1.0", true), ("0.10.0", false), ("0.10.1", false), ("1.0.0", false)]
        {
            assert_eq!(releases.newer(mine).unwrap().is_some(), newer, "{mine}");
        }
        assert_eq!(releases.newer("0.9.0").unwrap().unwrap().version, "0.10.0");
    }

    #[test]
    fn a_release_nod_cannot_use_is_passed_over() {
        let whole = serde_json::json!({
            "tag_name": "v0.2.0",
            "assets": [{ "name": SETUP, "size": 5, "digest": "sha256:AB" }],
        });
        assert_eq!(newer(&whole, "0.1.0").unwrap().sha256, "ab");
        let without = |path: &str, value: Value| {
            let mut answer = whole.clone();
            *answer.pointer_mut(path).unwrap() = value;
            newer(&answer, "0.1.0")
        };
        assert_eq!(without("/tag_name", "nightly".into()), None);
        assert_eq!(without("/tag_name", "v0.2.0/../..".into()), None);
        assert_eq!(without("/assets/0/name", "Nod-android-arm64.apk".into()), None);
        assert_eq!(without("/assets/0/digest", Value::Null), None);
        assert_eq!(without("/assets/0/size", (LARGEST + 1).into()), None);
        assert_eq!(newer(&Value::Null, "0.1.0"), None);
    }

    #[test]
    fn the_file_is_kept_only_when_it_is_the_one_github_names() {
        let fake = FakeReleases::start();
        let folder = tempfile::tempdir().unwrap();
        let setup = vec![7; 300_000];
        fake.publish("0.2.0", &setup);
        let releases = fake.client();
        let release = releases.newer("0.1.0").unwrap().unwrap();
        let mut seen = Vec::new();
        let path = releases.fetch(&release, &folder.path().join("update"), |percent| seen.push(percent)).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), setup);
        assert!(seen.is_sorted() && seen.len() > 1 && seen.last() == Some(&100), "{seen:?}");

        for (served, words) in [
            (vec![8; 300_000], "not the file GitHub names"),
            (vec![7; 300_001], "not the file GitHub names"),
            (vec![7; 299_999], "broke off"),
        ] {
            fake.serve(&served);
            let said = releases.fetch(&release, folder.path(), |_| {}).unwrap_err().to_string();
            assert!(said.contains(words), "{said}");
            assert!(!folder.path().join(Release::file_name("0.2.0")).exists());
        }
    }

    #[test]
    fn without_github_it_says_so() {
        let nowhere = Releases::at("http://127.0.0.1:9", "http://127.0.0.1:9");
        assert_eq!(nowhere.newer("0.1.0").unwrap_err().to_string(), "GitHub could not be reached");
        let insecure = Releases::at("https://127.0.0.1:9", "http://127.0.0.1:9");
        let release = Release { version: "0.2.0".into(), size: 1, sha256: String::new() };
        assert!(insecure.fetch(&release, Path::new("."), |_| {}).is_err());
    }
}
