use crate::context::{find_repo, Place};
use crate::fsutil;
use nod_protocol::chain::{Batch, BatchKind, Offer};
use nod_protocol::hex;
use nod_protocol::object::Object;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

// A commit this soon after an approved one in the same repo is taken to be part of a run.
const RUN_GAP_SECS: u64 = 10;
// More steps than this is not a rebase anyone meant; the numbers come from files in the repo.
const MAX_STEPS: u32 = 10_000;
const LATE_SECS: u64 = 3600;
const LATE_MOST: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holder {
    pub phone: String,
    pub listen: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Rebase {
    step: u32,
    total: u32,
    identity: String,
}

fn number(path: PathBuf) -> Option<u32> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

// Which folder depends on how git replays. `git am` uses the second, with a file named `applying`.
fn identity_in(git_dir: &Path) -> Option<(PathBuf, String)> {
    for folder in ["rebase-merge", "rebase-apply"] {
        let dir = git_dir.join(folder);
        if !dir.is_dir() || dir.join("applying").exists() {
            continue;
        }
        let identity = std::fs::read_to_string(dir.join("orig-head")).ok()?.trim().to_string();
        return (!identity.is_empty()).then_some((dir, identity));
    }
    None
}

fn rebase_in(git_dir: &Path) -> Option<Rebase> {
    let (dir, identity) = identity_in(git_dir)?;
    let merge = dir.ends_with("rebase-merge");
    let step = number(dir.join(if merge { "msgnum" } else { "next" }))?;
    let total = number(dir.join(if merge { "end" } else { "last" }))?;
    (1 <= step && step <= total && total <= MAX_STEPS).then_some(Rebase { step, total, identity })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Open {
    pub holder: Holder,
    pub repo: PathBuf,
    #[serde(default)]
    identity: Option<String>,
    pub batch: Batch,
}

impl Open {
    fn alive(&self, now: u64) -> bool {
        self.batch.alive(now)
            && (self.batch.kind == BatchKind::Run || {
                let running = find_repo(&self.repo).and_then(|place| identity_in(&place.git_dir));
                self.identity.is_some() && running.map(|(_, identity)| identity) == self.identity
            })
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    last: Option<(PathBuf, u64)>,
    open: Option<Open>,
    late: Vec<(String, u64)>,
}

pub struct Batches {
    path: PathBuf,
}

impl Batches {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    // A file that cannot be read is no batch, which only means the owner is asked again.
    fn load(&self) -> State {
        std::fs::read(&self.path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    fn change<R>(&self, change: impl FnOnce(&mut State) -> R) -> anyhow::Result<R> {
        let _held = fsutil::lock(&self.path)?;
        let mut state = self.load();
        let result = change(&mut state);
        fsutil::write_atomic(&self.path, &serde_json::to_vec(&state)?)?;
        Ok(result)
    }

    pub fn offer(&self, place: &Place, now: u64) -> Option<Offer> {
        if let Some(rebase) = rebase_in(&place.git_dir) {
            // Said for the last step too, so that the phone knows the rebase ends there.
            return Some(Offer { kind: BatchKind::Rebase, step: rebase.step, total: rebase.total });
        }
        let (repo, at) = self.load().last?;
        (repo == place.root && now >= at && now - at <= RUN_GAP_SECS).then(Offer::run)
    }

    pub fn open(
        &self,
        holder: Holder,
        place: &Place,
        offer: Offer,
        object: &Object,
        id: String,
        now: u64,
    ) -> anyhow::Result<()> {
        let identity = identity_in(&place.git_dir).map(|(_, identity)| identity);
        let batch = Batch::open(offer, object, id, now);
        self.change(|state| state.open = Some(Open { holder, repo: place.root.clone(), identity, batch }))
    }

    pub fn covering(&self, place: &Place, object: &Object, now: u64) -> Option<Open> {
        self.load().open.filter(|open| open.repo == place.root && open.alive(now) && open.batch.allows(object, now))
    }

    // Counts one use before it is made, so that a count that cannot be written down is never used.
    pub fn take(&self, place: &Place, object: &Object, now: u64) -> bool {
        self.change(|state| {
            let Some(open) = &mut state.open else { return false };
            let fits = open.repo == place.root && open.alive(now) && open.batch.allows(object, now);
            if fits {
                open.batch.left -= 1;
            }
            fits
        })
        .unwrap_or(false)
    }

    pub fn signed(&self, object: &Object, id: String, now: u64) {
        let _ = self.change(|state| {
            if let Some(open) = &mut state.open {
                let left = open.batch.left;
                open.batch.signed(object, id, now);
                open.batch.left = left;
            }
        });
    }

    pub fn approved(&self, place: &Place, now: u64) {
        let _ = self.change(|state| state.last = Some((place.root.clone(), now)));
    }

    pub fn last_repo(&self) -> Option<PathBuf> {
        self.load().last.map(|(repo, _)| repo)
    }

    pub fn may_be_approved(&self, object: &Object, now: u64) -> bool {
        let key = hex(&object.content_key());
        self.load().late.iter().any(|(one, at)| *one == key && now >= *at && now - at < LATE_SECS)
    }

    pub fn set_late(&self, object: &Object, late: bool, now: u64) {
        let key = hex(&object.content_key());
        if !late && self.load().late.iter().all(|(one, _)| *one != key) {
            return;
        }
        let _ = self.change(|state| {
            state.late.retain(|(one, at)| *one != key && now.saturating_sub(*at) < LATE_SECS);
            if late {
                state.late.push((key, now));
                let extra = state.late.len().saturating_sub(LATE_MOST);
                state.late.drain(..extra);
            }
        });
    }

    pub fn active(&self, now: u64) -> Option<Open> {
        self.load().open.filter(|open| open.alive(now))
    }

    pub fn end(&self) -> anyhow::Result<()> {
        self.change(|state| state.open = None).or_else(|e| {
            // Losing the memory of the last approval is better than leaving the batch open.
            std::fs::remove_file(&self.path).map_err(|_| e)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::commit_on;

    struct Fake {
        dir: tempfile::TempDir,
    }

    impl Fake {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            std::fs::create_dir_all(dir.path().join("work/.git")).unwrap();
            Self { dir }
        }

        fn place(&self) -> Place {
            find_repo(&self.dir.path().join("work")).unwrap()
        }

        fn rebase(&self, folder: &str, step: &str, total: &str, head: &str) {
            let (step_file, total_file) = if folder == "rebase-merge" { ("msgnum", "end") } else { ("next", "last") };
            let dir = self.place().git_dir.join(folder);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(step_file), step).unwrap();
            std::fs::write(dir.join(total_file), total).unwrap();
            std::fs::write(dir.join("orig-head"), head).unwrap();
        }

        fn finish(&self) {
            let _ = std::fs::remove_dir_all(self.place().git_dir.join("rebase-merge"));
        }

        fn batches(&self) -> Batches {
            Batches::new(self.dir.path().join("batches.json"))
        }
    }

    fn holder() -> Holder {
        Holder { phone: "a".into(), listen: "b".into() }
    }

    fn id(n: u32) -> String {
        format!("{n:040x}")
    }

    #[test]
    fn every_commit_of_a_rebase_says_which_step_it_is() {
        let fake = Fake::new();
        let batches = fake.batches();
        assert_eq!(batches.offer(&fake.place(), 100), None);
        fake.rebase("rebase-merge", "3\n", "10\n", "abc\n");
        assert_eq!(batches.offer(&fake.place(), 100), Some(Offer { kind: BatchKind::Rebase, step: 3, total: 10 }));
        fake.rebase("rebase-merge", "10", "10", "abc");
        let last = batches.offer(&fake.place(), 100).unwrap();
        assert!(last.step == 10 && !last.makes_sense(), "the last one is named, with nothing left to offer");
        for (step, total) in [("three", "10"), ("0", "10"), ("11", "10"), ("1", "10001")] {
            fake.rebase("rebase-merge", step, total, "abc");
            assert_eq!(batches.offer(&fake.place(), 100), None, "{step} of {total}");
        }
        fake.finish();
        fake.rebase("rebase-apply", "2", "5", "def");
        assert_eq!(batches.offer(&fake.place(), 100).unwrap().total, 5);
        std::fs::write(fake.place().git_dir.join("rebase-apply/applying"), "").unwrap();
        assert_eq!(batches.offer(&fake.place(), 100), None, "applying patches is not a rebase");
    }

    #[test]
    fn a_commit_soon_after_an_approved_one_in_the_same_repo_is_a_run() {
        let fake = Fake::new();
        let batches = fake.batches();
        batches.approved(&fake.place(), 100);
        assert_eq!(batches.offer(&fake.place(), 110), Some(Offer::run()));
        assert_eq!(batches.offer(&fake.place(), 111), None);
        assert_eq!(batches.offer(&fake.place(), 99), None, "a clock set back is not a run");
        assert_eq!(batches.offer(&Fake::new().place(), 105), None);
    }

    #[test]
    fn a_batch_covers_only_commits_that_sit_on_its_own() {
        let fake = Fake::new();
        let batches = fake.batches();
        let place = fake.place();
        batches.open(holder(), &place, Offer::run(), &commit_on(&id(1)), id(2), 100).unwrap();
        let next = commit_on(&id(2));
        assert!(batches.covering(&place, &next, 101).is_some());
        assert!(batches.take(&place, &next, 101));
        batches.signed(&next, id(3), 101);
        assert!(batches.take(&place, &commit_on(&id(3)), 102));
        assert!(!batches.take(&place, &commit_on(&id(9)), 102), "unrelated work asks again");
        assert!(!batches.take(&Fake::new().place(), &commit_on(&id(3)), 102));
        batches.end().unwrap();
        assert!(batches.active(102).is_none());
    }

    #[test]
    fn a_batch_runs_out() {
        let fake = Fake::new();
        let batches = fake.batches();
        let place = fake.place();
        batches.open(holder(), &place, Offer::run(), &commit_on(&id(0)), id(1), 100).unwrap();
        let mut signed = 1;
        while batches.take(&place, &commit_on(&id(signed)), 100) {
            batches.signed(&commit_on(&id(signed)), id(signed + 1), 100);
            signed += 1;
        }
        assert_eq!(signed, 25);
    }

    #[test]
    fn a_rebase_batch_ends_with_its_rebase() {
        let fake = Fake::new();
        let batches = fake.batches();
        fake.rebase("rebase-merge", "1", "10", "abc");
        let offer = batches.offer(&fake.place(), 100).unwrap();
        batches.open(holder(), &fake.place(), offer, &commit_on(&id(1)), id(2), 100).unwrap();
        assert!(batches.active(500).is_some());
        fake.rebase("rebase-merge", "1", "10", "another");
        assert!(batches.active(500).is_none());
        fake.finish();
        assert!(batches.active(500).is_none());
    }

    #[test]
    fn a_commit_that_ran_out_of_time_is_remembered_until_it_is_signed() {
        let fake = Fake::new();
        let batches = fake.batches();
        let commit = commit_on(&id(1));
        assert!(!batches.may_be_approved(&commit, 100));
        batches.set_late(&commit, true, 100);
        assert!(batches.may_be_approved(&commit, 3699));
        assert!(!batches.may_be_approved(&commit, 3700));
        assert!(!batches.may_be_approved(&commit_on(&id(2)), 101));
        batches.set_late(&commit, false, 200);
        assert!(!batches.may_be_approved(&commit, 201));
    }

    #[test]
    fn a_damaged_file_is_no_batch_and_one_that_cannot_be_written_approves_nothing() {
        let fake = Fake::new();
        std::fs::write(fake.dir.path().join("batches.json"), "{ broken").unwrap();
        assert!(fake.batches().active(1).is_none());
        let blocked = fake.dir.path().join("blocked");
        std::fs::create_dir_all(blocked.join("batches.json")).unwrap();
        let batches = Batches::new(blocked.join("batches.json"));
        let opened = batches.open(holder(), &fake.place(), Offer::run(), &commit_on(&id(1)), id(2), 100);
        assert!(opened.is_err());
        assert!(!batches.take(&fake.place(), &commit_on(&id(2)), 101));
    }
}
