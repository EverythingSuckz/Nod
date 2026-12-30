use crate::ui::controls::icons;
use gpui_kit_winui::Date;
use nod_core::audit::{Outcome, Record};
use time::format_description::well_known::Rfc3339;
use time::{Month, OffsetDateTime, UtcOffset};

#[derive(Clone, Copy, PartialEq)]
pub enum Mood {
    Good,
    Bad,
    Warn,
    Neutral,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Glyph(&'static str),
    // A picture, and what became of it.
    Badged(&'static str, &'static str),
}

pub struct Entry {
    pub mark: Mark,
    pub mood: Mood,
    pub title: String,
    pub detail: String,
    pub note: Option<String>,
    pub outcome: String,
}

type Words = &'static [(&'static str, &'static str)];

pub const RING: Words = &[("always", "Always"), ("away", "Only when I'm away")];
pub const DARK: Words = &[("system", "Use Windows setting"), ("on", "On"), ("off", "Off")];

fn setting_value(name: &str, value: &str) -> Option<(&'static str, String)> {
    let among = |words: Words| words.iter().find(|(word, _)| *word == value).map_or(value, |(_, said)| said).into();
    Some(match name {
        "limit_secs" => ("Time to answer", format!("{value} seconds")),
        "ring" => ("When the phone rings", among(RING)),
        "dark_mode" => ("Dark mode", among(DARK)),
        "relays" => ("Relays", if value.is_empty() { "Nod's own" } else { value }.into()),
        _ => return None,
    })
}

fn setting_changed(name: &str, from: &str, to: &str) -> (String, String) {
    let title = setting_value(name, to).map_or(name, |(title, _)| title);
    let say = |value: &str| setting_value(name, value).map_or(value.into(), |(_, said)| said);
    (format!("{title} changed"), format!("{} \u{2192} {}", say(from), say(to)))
}

pub fn describe(record: &Record) -> Entry {
    let part = |value: &Option<String>| value.clone().unwrap_or_default();
    let event = |mark, mood, title: &str, detail: String| Entry {
        mark,
        mood,
        title: title.into(),
        detail,
        note: None,
        outcome: String::new(),
    };
    match record.event.as_deref() {
        Some("setting") => {
            let (title, detail) = setting_changed(&part(&record.name), &part(&record.from), &part(&record.to));
            return event(Mark::Glyph(icons::SETTINGS), Mood::Neutral, &title, detail);
        }
        Some("linked") => {
            return event(Mark::Badged("phone", icons::YES), Mood::Good, "Phone linked", part(&record.name));
        }
        Some("unlinked") => {
            return event(Mark::Badged("phone", icons::NO), Mood::Neutral, "Phone unlinked", part(&record.name));
        }
        Some("on") => {
            let detail = "Git asks before it signs".into();
            return event(Mark::Badged("power", icons::YES), Mood::Good, "Nod turned on", detail);
        }
        Some("off") => {
            let detail = "Git is back to how it was before".into();
            return event(Mark::Badged("power", icons::NO), Mood::Warn, "Nod turned off", detail);
        }
        Some(other) => return event(Mark::Glyph(icons::INFO), Mood::Neutral, "Note", other.into()),
        None => {}
    }
    let by = record.signed_by.clone().unwrap_or_else(|| "a device".into());
    let denied = || record.devices.iter().find(|device| device.did == "denied").map(|device| device.name.clone());
    let (badge, mood, outcome) = match record.outcome {
        Some(Outcome::Signed) if record.batch => (icons::YES, Mood::Good, format!("In a batch, by {by}")),
        Some(Outcome::Signed) => (icons::YES, Mood::Good, format!("Approved on {by}")),
        Some(Outcome::Denied) => {
            (icons::NO, Mood::Bad, denied().map_or("Denied".into(), |device| format!("Denied on {device}")))
        }
        Some(Outcome::TimedOut) => (icons::LOOK, Mood::Warn, "Nobody answered".into()),
        Some(Outcome::Failed) => (icons::LOOK, Mood::Bad, "Could not ask".into()),
        None => (icons::LOOK, Mood::Neutral, String::new()),
    };
    let mut detail = match (&record.repo, &record.branch) {
        (Some(repo), Some(branch)) => format!("{repo} on {branch}"),
        (Some(repo), None) => repo.clone(),
        _ => String::new(),
    };
    if let Some(program) = &record.program {
        detail.push_str(if detail.is_empty() { "Asked by " } else { ", asked by " });
        detail.push_str(program);
    }
    let note = match record.outcome {
        Some(Outcome::Denied) => record.reason.as_ref().map(|reason| format!("You said: {reason}")),
        Some(Outcome::Failed) => record.reason.as_ref().map(|reason| sentence(reason)),
        _ => record.parent_unsigned.then(|| "The commit before it is not signed.".into()),
    };
    let title = match (&record.tag, &record.subject) {
        (Some(tag), _) => format!("Tag {tag}"),
        (None, Some(subject)) if !subject.trim().is_empty() => subject.clone(),
        _ => "A commit".into(),
    };
    let mark = Mark::Badged(if record.tag.is_some() { "tag" } else { kind_of_commit(&title) }, badge);
    Entry { mark, mood, title, detail, note, outcome }
}

// Told by the titles git writes itself.
fn kind_of_commit(title: &str) -> &'static str {
    const MERGES: [&str; 5] = ["branch '", "branches '", "remote-tracking branch '", "tag '", "pull request #"];
    match title.split_once(' ') {
        Some(("Merge", what)) if MERGES.iter().any(|start| what.starts_with(start)) => "merge",
        Some(("Revert" | "Reapply", what)) if what.starts_with('"') => "revert",
        _ => "commit",
    }
}

// Reasons are written to follow a colon; here they stand alone.
pub(super) fn sentence(text: &str) -> String {
    let mut letters = text.trim_end_matches('.').chars();
    let first = letters.next().map(|first| first.to_uppercase().to_string()).unwrap_or_default();
    format!("{first}{}.", letters.as_str())
}

pub fn local_now() -> OffsetDateTime {
    let offset = UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC);
    OffsetDateTime::now_utc().to_offset(offset)
}

pub(super) fn short_month(month: Month) -> &'static str {
    match month {
        Month::January => "Jan",
        Month::February => "Feb",
        Month::March => "Mar",
        Month::April => "Apr",
        Month::May => "May",
        Month::June => "Jun",
        Month::July => "Jul",
        Month::August => "Aug",
        Month::September => "Sep",
        Month::October => "Oct",
        Month::November => "Nov",
        Month::December => "Dec",
    }
}

pub fn today(now: OffsetDateTime) -> Option<Date> {
    let day = now.date();
    Date::new(day.year().try_into().ok()?, u8::from(day.month()) as i8, day.day() as i8).ok()
}

pub fn on_day(time: &str, now: OffsetDateTime) -> Option<Date> {
    today(OffsetDateTime::parse(time, &Rfc3339).ok()?.to_offset(now.offset()))
}

pub fn when(time: &str, now: OffsetDateTime) -> (String, String) {
    let Ok(parsed) = OffsetDateTime::parse(time, &Rfc3339) else { return ("Earlier".into(), time.to_string()) };
    let local = parsed.to_offset(now.offset());
    let day = match (now.date() - local.date()).whole_days() {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ if local.year() == now.year() => format!("{} {}", local.day(), short_month(local.month())),
        _ => format!("{} {} {}", local.day(), short_month(local.month()), local.year()),
    };
    (day, format!("{:02}:{:02}", local.hour(), local.minute()))
}

pub fn tidy_path(path: &str) -> String {
    let unified = path.replace('/', "\\");
    let mut parts: Vec<&str> = Vec::new();
    for part in unified.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.len() > 1 {
                    parts.pop();
                }
            }
            other => parts.push(other),
        }
    }
    let joined = parts.join("\\");
    if unified.starts_with("\\\\") {
        format!("\\\\{joined}")
    } else {
        joined
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nod_core::audit::DeviceNote;
    use time::macros::datetime;

    fn record(outcome: Outcome) -> Record {
        Record {
            outcome: Some(outcome),
            subject: Some("Add flow".into()),
            repo: Some("Nod".into()),
            branch: Some("main".into()),
            signed_by: Some("Phone (2)".into()),
            ..Record::default()
        }
    }

    #[test]
    fn a_commit_says_where_it_was_who_asked_and_who_answered() {
        let signed = Record { program: Some("Claude Code".into()), ..record(Outcome::Signed) };
        let entry = describe(&signed);
        assert_eq!(
            (entry.title.as_str(), entry.detail.as_str(), entry.outcome.as_str(), entry.note),
            ("Add flow", "Nod on main, asked by Claude Code", "Approved on Phone (2)", None)
        );
        assert!(entry.mood == Mood::Good);
        let batch = describe(&Record { batch: true, parent_unsigned: true, ..record(Outcome::Signed) });
        assert_eq!(batch.outcome, "In a batch, by Phone (2)");
        assert_eq!(batch.note.as_deref(), Some("The commit before it is not signed."));
        assert_eq!(describe(&Record { tag: Some("v1".into()), ..record(Outcome::Signed) }).title, "Tag v1");
    }

    #[test]
    fn each_outcome_has_its_own_words() {
        let devices = vec![
            DeviceNote { name: "DESKTOP".into(), did: "no answer".into() },
            DeviceNote { name: "Phone".into(), did: "denied".into() },
        ];
        let denied = describe(&Record { devices, reason: Some("Split it in two".into()), ..record(Outcome::Denied) });
        assert_eq!(
            (denied.outcome.as_str(), denied.note.as_deref()),
            ("Denied on Phone", Some("You said: Split it in two"))
        );
        assert_eq!(describe(&record(Outcome::TimedOut)).outcome, "Nobody answered");
        let failed = describe(&Record { reason: Some("there is no key".into()), ..record(Outcome::Failed) });
        assert_eq!((failed.outcome.as_str(), failed.note.as_deref()), ("Could not ask", Some("There is no key.")));
        let bare = Record { repo: None, program: Some("git".into()), ..record(Outcome::Signed) };
        assert_eq!(describe(&bare).detail, "Asked by git");
    }

    #[test]
    fn events_are_named() {
        let event = |event: &str, name: &str| {
            let entry = describe(&Record { event: Some(event.into()), name: Some(name.into()), ..Record::default() });
            (entry.title, entry.detail)
        };
        assert_eq!(event("linked", "Phone"), ("Phone linked".into(), "Phone".into()));
        assert_eq!(event("off", "").0, "Nod turned off");
    }

    #[test]
    fn what_was_signed_has_its_own_picture() {
        for (title, picture) in [
            ("feat: add a list", "commit"),
            ("Merge branch 'dev' into main", "merge"),
            ("Merge pull request #12 from someone/fix", "merge"),
            ("Merge the two pages into one", "commit"),
            ("Revert \"feat: add a list\"", "revert"),
            ("Revert to the old colours", "commit"),
        ] {
            let commit = Record { subject: Some(title.into()), ..record(Outcome::Signed) };
            assert_eq!(describe(&commit).mark, Mark::Badged(picture, icons::YES), "{title}");
            let tag = Record { tag: Some("v1".into()), outcome: Some(Outcome::Denied), ..commit };
            assert_eq!(describe(&tag).mark, Mark::Badged("tag", icons::NO));
        }
    }

    #[test]
    fn a_changed_setting_is_told_in_the_words_of_the_settings_page() {
        for (name, from, to, title, detail) in [
            ("limit_secs", "110", "200", "Time to answer changed", "110 seconds \u{2192} 200 seconds"),
            ("ring", "always", "away", "When the phone rings changed", "Always \u{2192} Only when I'm away"),
            ("dark_mode", "system", "off", "Dark mode changed", "Use Windows setting \u{2192} Off"),
            ("relays", "", "wss://a.test", "Relays changed", "Nod's own \u{2192} wss://a.test"),
            ("odd", "1", "2", "odd changed", "1 \u{2192} 2"),
        ] {
            assert_eq!(setting_changed(name, from, to), (title.into(), detail.into()));
        }
        let settings = nod_core::settings::Settings::default();
        for name in ["limit_secs", "ring", "dark_mode", "relays"] {
            let value = settings.get(name).unwrap();
            assert_ne!(setting_changed(name, &value, &value).0, format!("{name} changed"));
        }
    }

    #[test]
    fn times_are_shown_in_local_time() {
        let now = datetime!(2026-10-01 16:30:00 +5:30);
        let at = |time| {
            let (day, clock) = when(time, now);
            format!("{day} {clock}")
        };
        assert_eq!(at("2026-10-01T10:32:00Z"), "Today 16:02");
        assert_eq!(at("2026-09-30T20:32:00Z"), "Today 02:02");
        assert_eq!(at("2026-09-30T10:32:00Z"), "Yesterday 16:02");
        assert_eq!(at("2026-09-20T10:32:00Z"), "20 Sep 16:02");
        assert_eq!(at("2025-09-20T10:32:00Z"), "20 Sep 2025 16:02");
        assert_eq!(when("not a time", now), ("Earlier".into(), "not a time".into()));
        assert_eq!(on_day("2026-09-30T20:32:00Z", now), Date::new(2026, 10, 1).ok(), "a day later than in UTC");
        assert_eq!(on_day("not a time", now), None);
    }

    #[test]
    fn paths_are_shown_with_backslashes_and_no_dot_dot() {
        assert_eq!(
            tidy_path(r"C:\Program Files (x86)\gnupg\..\Gpg4win\bin\pinentry.exe"),
            r"C:\Program Files (x86)\Gpg4win\bin\pinentry.exe"
        );
        assert_eq!(tidy_path("C:/Program Files (x86)/GnuPG/bin/gpg.exe"), r"C:\Program Files (x86)\GnuPG\bin\gpg.exe");
        assert_eq!(tidy_path(r"C:\a\.\b\\c"), r"C:\a\b\c");
        assert_eq!(tidy_path(r"C:\..\x"), r"C:\x");
        assert_eq!(tidy_path("gpg"), "gpg");
        assert_eq!(tidy_path(r"\\server\share\a\..\b"), r"\\server\share\b");
    }
}
