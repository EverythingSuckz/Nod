// Keeps a batch to the work it was approved for, going only by the commits themselves.
use crate::object::Object;
use serde::{Deserialize, Serialize};

pub const CAP_SECS: u64 = 900;
pub const QUIET_SECS: u64 = 30;
pub const RUN_LIMIT: u32 = 25;
// Commits a rebase may sign beyond the number it showed, for ones redone after a conflict.
pub const SPARE: u32 = 3;
// The most any batch may sign, whatever the PC says. A longer rebase asks again.
pub const MOST: u32 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BatchKind {
    Rebase,
    Run,
}

// A run has no step, and its total is the most commits approving it would cover.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub kind: BatchKind,
    pub step: u32,
    pub total: u32,
}

impl Offer {
    pub fn run() -> Self {
        Offer { kind: BatchKind::Run, step: 0, total: RUN_LIMIT }
    }

    pub fn remaining(&self) -> u32 {
        let left = self.total.saturating_add(1).saturating_sub(self.step.max(1));
        left.min(MOST)
    }

    pub fn makes_sense(&self) -> bool {
        let steps_fit = match self.kind {
            BatchKind::Run => self.step == 0,
            BatchKind::Rebase => (1..=self.total).contains(&self.step),
        };
        steps_fit && self.remaining() >= 2
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Made {
    id: String,
    parent: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Batch {
    pub kind: BatchKind,
    pub left: u32,
    pub opened_at: u64,
    pub last_at: u64,
    made: Vec<Made>,
}

impl Batch {
    pub fn open(offer: Offer, object: &Object, id: String, now: u64) -> Self {
        let covered = match offer.kind {
            BatchKind::Run => offer.remaining().min(RUN_LIMIT),
            BatchKind::Rebase => (offer.remaining() + SPARE).min(MOST),
        };
        let first = Made { id, parent: object.first_parent().map(str::to_string) };
        Batch { kind: offer.kind, left: covered - 1, opened_at: now, last_at: now, made: vec![first] }
    }

    pub fn expires_at(&self) -> u64 {
        let cap = self.opened_at.saturating_add(CAP_SECS);
        match self.kind {
            BatchKind::Rebase => cap,
            BatchKind::Run => cap.min(self.last_at.saturating_add(QUIET_SECS)),
        }
    }

    pub fn alive(&self, now: u64) -> bool {
        self.left > 0 && now >= self.opened_at && now < self.expires_at()
    }

    // A commit belongs when it sits on one already signed here, or redoes one of them.
    pub fn allows(&self, object: &Object, now: u64) -> bool {
        let Some(parent) = object.first_parent() else { return false };
        self.alive(now)
            && object.kind == crate::object::Kind::Commit
            && self.made.iter().any(|made| made.id == parent || made.parent.as_deref() == Some(parent))
    }

    pub fn signed(&mut self, object: &Object, id: String, now: u64) {
        self.left = self.left.saturating_sub(1);
        self.last_at = now;
        self.made.push(Made { id, parent: object.first_parent().map(str::to_string) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::parse;

    fn commit(parent: &str) -> Object {
        let parent = if parent.is_empty() { String::new() } else { format!("parent {}\n", id(parent)) };
        let text =
            format!("tree {0}\n{parent}author A <a@b.c> 1 +0000\ncommitter A <a@b.c> 1 +0000\n\nx\n", "4".repeat(40));
        parse(text.as_bytes()).unwrap()
    }

    fn id(name: &str) -> String {
        name.repeat(40)
    }

    fn rebase(step: u32, total: u32) -> Offer {
        Offer { kind: BatchKind::Rebase, step, total }
    }

    #[test]
    fn a_batch_follows_its_own_commits_and_no_others() {
        let mut batch = Batch::open(rebase(1, 4), &commit("a"), id("b"), 100);
        assert!(batch.allows(&commit("b"), 101), "on top of the first");
        assert!(batch.allows(&commit("a"), 101), "the first one done again");
        assert!(!batch.allows(&commit("c"), 101), "somewhere else");
        assert!(!batch.allows(&commit(""), 101), "a new history");
        batch.signed(&commit("b"), id("c"), 101);
        assert!(batch.allows(&commit("c"), 102) && batch.allows(&commit("b"), 102));
        assert!(!batch.allows(&commit("d"), 102));
    }

    #[test]
    fn a_tag_is_never_part_of_a_batch() {
        let tag = format!("object {}\ntype commit\ntag v1\ntagger A <a@b.c> 1 +0000\n\nx\n", id("b"));
        let batch = Batch::open(rebase(1, 4), &commit("a"), id("b"), 100);
        assert!(!batch.allows(&parse(tag.as_bytes()).unwrap(), 101));
    }

    #[test]
    fn a_batch_runs_out_of_commits() {
        let mut batch = Batch::open(rebase(3, 4), &commit("a"), id("b"), 100);
        assert_eq!(batch.left, 4, "one more step and three spare");
        for _ in 0..4 {
            assert!(batch.allows(&commit("b"), 101));
            batch.signed(&commit("b"), id("b"), 101);
        }
        assert!(!batch.allows(&commit("b"), 101));
        assert_eq!(Batch::open(rebase(1, 9_000), &commit("a"), id("b"), 0).left, MOST - 1);
    }

    #[test]
    fn a_run_ends_when_it_goes_quiet_and_everything_ends_after_a_while() {
        let mut run = Batch::open(Offer::run(), &commit("a"), id("b"), 100);
        assert_eq!(run.left, RUN_LIMIT - 1);
        assert!(run.allows(&commit("b"), 129) && !run.allows(&commit("b"), 130));
        run.signed(&commit("b"), id("c"), 120);
        assert!(run.allows(&commit("c"), 149) && !run.allows(&commit("c"), 150));
        let rebase = Batch::open(rebase(1, 9), &commit("a"), id("b"), 100);
        assert!(rebase.allows(&commit("b"), 999) && !rebase.allows(&commit("b"), 1_000));
        assert!(!rebase.allows(&commit("b"), 99), "a clock set back does not stretch it");
    }

    #[test]
    fn an_offer_must_add_up() {
        assert!(Offer::run().makes_sense() && rebase(1, 2).makes_sense());
        for bad in [rebase(0, 5), rebase(6, 5), rebase(5, 5), rebase(1, 1)] {
            assert!(!bad.makes_sense(), "{bad:?}");
        }
        let odd = Offer { kind: BatchKind::Run, step: 3, total: 9 };
        assert!(!odd.makes_sense());
    }
}
