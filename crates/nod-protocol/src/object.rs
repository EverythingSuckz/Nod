use crate::{hex, Error, Result};
use sha1::Digest as _;

pub const SIG_BEGIN: &str = "-----BEGIN SSH SIGNATURE-----\n";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Commit,
    Tag,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Commit => "commit",
            Kind::Tag => "tag",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    pub name: String,
    pub email: String,
    pub time: i64,
    pub zone: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    pub kind: Kind,
    pub target: String,
    pub parents: Vec<String>,
    pub author: Person,
    // A tag has only the person who made it, who is here as well.
    pub committer: Person,
    pub tag: Option<String>,
    pub target_type: Option<String>,
    // Header lines Nod has no name for, such as `encoding`, kept so they are never hidden.
    pub extra: Vec<String>,
    pub message: String,
    raw: Vec<u8>,
}

fn is_object_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn person(text: &str) -> Result<Person> {
    let bad = Error("the author line is malformed");
    let open = text.find('<').ok_or(bad)?;
    let close = text.rfind('>').filter(|close| *close > open).ok_or(bad)?;
    let mut rest = text[close + 1..].split_whitespace();
    let (time, zone) = (rest.next().ok_or(bad)?, rest.next().ok_or(bad)?);
    let zone_fits = zone.len() == 5
        && matches!(zone.as_bytes()[0], b'+' | b'-')
        && zone.bytes().skip(1).all(|b| b.is_ascii_digit());
    if rest.next().is_some() || !zone_fits {
        return Err(bad);
    }
    Ok(Person {
        name: text[..open].trim().to_string(),
        email: text[open + 1..close].to_string(),
        time: time.parse().map_err(|_| bad)?,
        zone: zone.to_string(),
    })
}

pub fn parse(raw: &[u8]) -> Result<Object> {
    let split = raw.windows(2).position(|pair| pair == b"\n\n");
    let (head, body) = match split {
        Some(at) => (&raw[..at], &raw[at + 2..]),
        None => return Err(Error("this is not a commit or a tag")),
    };
    if raw.contains(&0) {
        return Err(Error("the commit holds a zero byte"));
    }
    let head = String::from_utf8_lossy(head);
    let mut headers: Vec<(String, String)> = Vec::new();
    for line in head.split('\n') {
        if let Some(more) = line.strip_prefix(' ') {
            let last = headers.last_mut().ok_or(Error("this is not a commit or a tag"))?;
            last.1.push('\n');
            last.1.push_str(more);
            continue;
        }
        let (name, value) = line.split_once(' ').ok_or(Error("this is not a commit or a tag"))?;
        headers.push((name.to_string(), value.to_string()));
    }
    let mut left = headers.into_iter().peekable();
    let mut take =
        |wanted: &str| -> Option<String> { left.next_if(|(name, _)| name == wanted).map(|(_, value)| value) };
    let not_ours = Error("this is not a commit or a tag");
    let object = if let Some(tree) = take("tree") {
        let mut parents = Vec::new();
        while let Some(parent) = take("parent") {
            parents.push(parent);
        }
        let author = person(&take("author").ok_or(not_ours)?)?;
        let committer = person(&take("committer").ok_or(not_ours)?)?;
        let mut extra = Vec::new();
        for (name, value) in left {
            if matches!(name.as_str(), "tree" | "parent" | "author" | "committer" | "gpgsig" | "gpgsig-sha256") {
                return Err(Error("the commit has a header in the wrong place"));
            }
            extra.push(format!("{name} {value}"));
        }
        Object {
            kind: Kind::Commit,
            target: tree,
            parents,
            author,
            committer,
            tag: None,
            target_type: None,
            extra,
            message: String::from_utf8_lossy(body).into_owned(),
            raw: raw.to_vec(),
        }
    } else {
        let target = take("object").ok_or(not_ours)?;
        let target_type = take("type").ok_or(not_ours)?;
        let tag = take("tag").ok_or(not_ours)?;
        let tagger = person(&take("tagger").ok_or(not_ours)?)?;
        if left.next().is_some() {
            return Err(Error("the tag has a header Nod does not know"));
        }
        Object {
            kind: Kind::Tag,
            target,
            parents: Vec::new(),
            author: tagger.clone(),
            committer: tagger,
            tag: Some(tag),
            target_type: Some(target_type),
            extra: Vec::new(),
            message: String::from_utf8_lossy(body).into_owned(),
            raw: raw.to_vec(),
        }
    };
    let same_size = object.parents.iter().all(|parent| parent.len() == object.target.len());
    if !is_object_id(&object.target) || !object.parents.iter().all(|id| is_object_id(id)) || !same_size {
        return Err(Error("the commit names an object by a malformed ID"));
    }
    Ok(object)
}

impl Object {
    pub fn raw(&self) -> &[u8] {
        &self.raw
    }

    pub fn subject(&self) -> &str {
        self.message.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("")
    }

    pub fn body(&self) -> &str {
        self.message.split_once('\n').map_or("", |(_, rest)| rest.trim())
    }

    pub fn first_parent(&self) -> Option<&str> {
        self.parents.first().map(String::as_str)
    }

    fn sha256_repo(&self) -> bool {
        self.target.len() == 64
    }

    pub fn signed(&self, armored: &str) -> Vec<u8> {
        if self.kind == Kind::Tag {
            return [self.raw.as_slice(), armored.as_bytes()].concat();
        }
        let split = self.raw.windows(2).position(|pair| pair == b"\n\n").map_or(0, |at| at + 1);
        let mut out = self.raw[..split].to_vec();
        out.extend_from_slice(if self.sha256_repo() { b"gpgsig-sha256" } else { b"gpgsig" });
        for line in armored.trim_end_matches('\n').split('\n') {
            out.push(b' ');
            out.extend_from_slice(line.as_bytes());
            out.push(b'\n');
        }
        out.extend_from_slice(&self.raw[split..]);
        out
    }

    pub fn signed_id(&self, armored: &str) -> String {
        object_id(self.kind, &self.signed(armored), self.sha256_repo())
    }

    // What stays the same when the same commit is tried again: everything but the two times.
    pub fn content_key(&self) -> [u8; 32] {
        let mut hash = sha2::Sha256::new();
        let mut field = |text: &str| {
            hash.update((text.len() as u32).to_be_bytes());
            hash.update(text.as_bytes());
        };
        field("nod/2/content");
        field(self.kind.name());
        field(&self.target);
        field(self.target_type.as_deref().unwrap_or(""));
        field(self.tag.as_deref().unwrap_or(""));
        field(&self.parents.join(" "));
        for person in [&self.author, &self.committer] {
            field(&person.name);
            field(&person.email);
        }
        field(&self.extra.join("\n"));
        field(&self.message);
        hash.finalize().into()
    }
}

pub fn unsigned(stored: &[u8]) -> (Vec<u8>, Option<String>) {
    let head = stored.windows(2).position(|pair| pair == b"\n\n").map_or(stored.len(), |at| at + 1);
    let (mut payload, mut signature) = (Vec::with_capacity(stored.len()), None::<String>);
    let mut within = false;
    for line in stored[..head].split_inclusive(|b| *b == b'\n') {
        let more = if line.starts_with(b" ") { within.then_some(&line[1..]) } else { None };
        let first = line.strip_prefix(b"gpgsig ").or(line.strip_prefix(b"gpgsig-sha256 "));
        within = more.is_some() || first.is_some();
        match more.or(first) {
            Some(text) => signature.get_or_insert_default().push_str(&String::from_utf8_lossy(text)),
            None => payload.extend_from_slice(line),
        }
    }
    payload.extend_from_slice(&stored[head..]);
    (payload, signature)
}

pub fn object_id(kind: Kind, bytes: &[u8], sha256: bool) -> String {
    let head = format!("{} {}\0", kind.name(), bytes.len());
    if sha256 {
        hex(&sha2::Sha256::new().chain_update(head).chain_update(bytes).finalize())
    } else {
        hex(&sha1::Sha1::new().chain_update(head).chain_update(bytes).finalize())
    }
}

fn hidden(c: char, before: Option<char>) -> bool {
    match c {
        '\n' | '\t' => false,
        '\u{200D}' => !before.is_some_and(|b| b as u32 >= 0x2190),
        '\u{00AD}' | '\u{034F}' | '\u{061C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}' => true,
        '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' => true,
        '\u{2060}'..='\u{206F}' | '\u{3164}' | '\u{FEFF}' | '\u{FFA0}' | '\u{FFF0}'..='\u{FFFB}' => true,
        '\u{E0000}'..='\u{E0FFF}' => true,
        c => c.is_control(),
    }
}

// Characters that would not show, or would reorder the ones around them, are written out.
pub fn visible(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let mut out = String::with_capacity(text.len());
    let mut before = None;
    for c in text.chars() {
        if hidden(c, before) {
            out.push_str(&format!("[U+{:04X}]", c as u32));
        } else {
            out.push(c);
        }
        before = Some(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMMIT: &str = "tree 4b825dc642cb6eb9a060e54bf8d69288fbee4904\nparent 3f9c21e0000000000000000000000000000000aa\nauthor Alex Doe <alex@example.com> 1766480000 +0530\ncommitter Alex Doe <alex@example.com> 1766480001 +0530\n\nfix: stop the retry loop\n\nWhy.\n";
    const TAG: &str = "object 3f9c21e0000000000000000000000000000000aa\ntype commit\ntag v1.2.0\ntagger Alex <alex@example.com> 1766480000 +0000\n\nRelease\n";

    #[test]
    fn a_signature_comes_off_a_commit_as_it_went_on() {
        let armored = format!("{SIG_BEGIN}AAAA\nBBBB\n-----END SSH SIGNATURE-----\n");
        for text in [COMMIT.to_string(), COMMIT.replace("\n\nfix", "\nencoding latin1\n more\n\nfix")] {
            let object = parse(text.as_bytes()).unwrap();
            assert_eq!(unsigned(&object.signed(&armored)), (text.clone().into_bytes(), Some(armored.clone())));
            assert_eq!(unsigned(text.as_bytes()), (text.into_bytes(), None));
        }
        let in_the_message = COMMIT.replace("Why.", "gpgsig fake\n more");
        assert_eq!(unsigned(in_the_message.as_bytes()).1, None);
    }

    #[test]
    fn a_commit_is_read_in_full() {
        let object = parse(COMMIT.as_bytes()).unwrap();
        assert_eq!(object.kind, Kind::Commit);
        assert_eq!(object.subject(), "fix: stop the retry loop");
        assert_eq!(object.first_parent(), Some("3f9c21e0000000000000000000000000000000aa"));
        assert_eq!(object.author.name, "Alex Doe");
        assert_eq!((object.committer.time, object.committer.zone.as_str()), (1766480001, "+0530"));
        assert_eq!(object.raw(), COMMIT.as_bytes());
    }

    #[test]
    fn a_tag_is_read_in_full() {
        let object = parse(TAG.as_bytes()).unwrap();
        assert_eq!((object.kind, object.tag.as_deref()), (Kind::Tag, Some("v1.2.0")));
        assert_eq!(object.target_type.as_deref(), Some("commit"));
    }

    #[test]
    fn anything_else_is_refused() {
        let doubled = COMMIT.replace("author", "tree 4b825dc642cb6eb9a060e54bf8d69288fbee4904\nauthor");
        let late_parent = COMMIT.replace("\n\nfix", "\nparent 3f9c21e0000000000000000000000000000000ab\n\nfix");
        let signed = COMMIT.replace("\n\nfix", "\ngpgsig x\n y\n\nfix");
        for bad in [
            "",
            "hello",
            "hello\n\nworld",
            "tree zz\n\nx",
            &COMMIT.replace("4b825d", "4b825X"),
            &COMMIT.replace(" +0530\n", "\n"),
            &COMMIT.replace("fix", "f\0x"),
            &doubled,
            &late_parent,
            &signed,
            &TAG.replace("tagger", "other"),
        ] {
            assert!(parse(bad.as_bytes()).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn headers_nod_does_not_know_are_kept_in_view() {
        let object = parse(COMMIT.replace("\n\nfix", "\nencoding ISO-8859-1\n\nfix").as_bytes()).unwrap();
        assert_eq!(object.extra, ["encoding ISO-8859-1"]);
    }

    #[test]
    fn the_same_commit_tried_again_has_the_same_content_key() {
        let key = |text: &str| parse(text.as_bytes()).unwrap().content_key();
        let first = key(COMMIT);
        assert_eq!(first, key(&COMMIT.replace("1766480000", "1766489999").replace("1766480001", "1766489999")));
        for changed in [
            COMMIT.replace("Why.", "Why?"),
            COMMIT.replace("4b825d", "4b825e"),
            COMMIT.replace("3f9c21e", "3f9c21f"),
            COMMIT.replace("author Alex", "author Alec"),
            COMMIT.replace("\n\nfix", "\nencoding x\n\nfix"),
        ] {
            assert_ne!(first, key(&changed));
        }
    }

    #[test]
    fn hidden_characters_are_written_out() {
        assert_eq!(visible("a\u{202E}b"), "a[U+202E]b");
        assert_eq!(visible("one\r\ntwo\tthree"), "one\ntwo\tthree");
        assert_eq!(visible("a\rb\u{1b}[0m"), "a[U+000D]b[U+001B][0m");
        assert_eq!(visible("x\u{200D}y"), "x[U+200D]y");
        assert_eq!(visible("\u{1F468}\u{200D}\u{1F4BB}"), "\u{1F468}\u{200D}\u{1F4BB}");
        assert_eq!(visible("caf\u{e9} \u{0D28}\u{0D4B}\u{0D21}\u{0D4D}"), "caf\u{e9} \u{0D28}\u{0D4B}\u{0D21}\u{0D4D}");
    }
}
