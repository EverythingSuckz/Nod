use nod_core::audit::{AuditLog, Outcome};
use nod_core::batch::Batches;
use nod_core::context::find_repo;
use nod_core::devices::{Devices, Pc};
use nod_core::link::{test_phone, LinkNews, Linking, SharedLinking};
use nod_core::paths::Paths;
use nod_core::prompt::{LocalPrompter, PhoneState};
use nod_core::settings::{change, Settings};
use nod_core::sign::{sign, Host};
use nod_core::store::{link_target, MemoryStore, SecretStore};
use nod_core::testing::*;
use nod_protocol::messages::How;
use nod_protocol::nostr;
use nod_protocol::object::{parse, Object};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::scope;
use std::time::{Duration, Instant};

const SOON: Duration = Duration::from_secs(12);
const NOW: Duration = Duration::ZERO;

struct World {
    repo: Repo,
    paths: Paths,
    store: MemoryStore,
    relays: [FakeRelay; 2],
    push: FakePush,
    mozilla: FakeMozilla,
    prompter: FakePrompter,
    limit: Duration,
    away: bool,
    live: bool,
    stop: AtomicBool,
}

impl Host for World {
    fn store(&self) -> &dyn SecretStore {
        &self.store
    }
    fn prompter(&self) -> &dyn LocalPrompter {
        &self.prompter
    }
    fn is_away(&self) -> bool {
        self.away
    }
    fn programs(&self) -> Vec<String> {
        vec!["git.exe".into(), "claude.exe".into()]
    }
    fn pc_name(&self) -> String {
        "DESKTOP".into()
    }
    fn setup_command(&self) -> String {
        "nod.exe setup".into()
    }
    fn mozilla(&self) -> Option<String> {
        (!self.live).then(|| self.mozilla.url())
    }
    fn limit(&self) -> Option<Duration> {
        Some(self.limit)
    }
    fn stop(&self) -> Option<&AtomicBool> {
        Some(&self.stop)
    }
}

impl World {
    fn new(tap: Tap, after: Duration) -> Self {
        let repo = Repo::new();
        let paths = Paths::in_dir(&repo.dir.path().join("nod"));
        let relays = [FakeRelay::start(), FakeRelay::start()];
        let list = relays.each_ref().map(FakeRelay::url).join(" ");
        change(&paths, 1, "relays", &list).unwrap();
        repo.write("a.txt", "one\n");
        repo.commit("First");
        Self {
            repo,
            paths,
            store: MemoryStore::default(),
            relays,
            push: FakePush::start(),
            mozilla: FakeMozilla::start(),
            prompter: FakePrompter::new(tap, after),
            limit: SOON,
            away: false,
            live: false,
            stop: AtomicBool::default(),
        }
    }

    fn with_pc(self) -> Self {
        let sign = self.prompter.key.passkey().line();
        Devices::change(&self.paths, |devices| {
            devices.pc = Some(Pc { name: "DESKTOP".into(), sign, ..Pc::default() });
            Ok(())
        })
        .unwrap();
        self
    }

    fn linked(&self) -> FakePhone {
        let mut phone = FakePhone::new(&self.push);
        let settings = Settings::load(&self.paths).unwrap();
        let mut linking = Linking::start(&settings, "DESKTOP");
        assert!(wait_until(SOON, || self.relays.iter().all(|relay| relay.listeners() > 0)));
        let number = phone.scan(&linking.invite.text());
        loop {
            match linking.news(SOON).unwrap() {
                LinkNews::Answered { number: shown, .. } => {
                    assert_eq!(shown, number, "both screens show the same number");
                    break;
                }
                LinkNews::Relays(_) => {}
                other => panic!("{other:?}"),
            }
        }
        linking.accept(&self.paths, &self.store, "DESKTOP").unwrap();
        phone
    }

    fn next(&self, name: &str) -> Object {
        self.repo.write(name, name);
        self.repo.commit_object(&format!("Add {name}"))
    }

    fn sign(&self, object: &Object) -> Result<String, String> {
        sign(self, &self.paths, &self.repo.path(), object.raw())
    }

    fn sign_with(&self, object: &Object, phone: &mut FakePhone, tap: Tap) -> Result<String, String> {
        scope(|scope| {
            let answering = scope.spawn(move || phone.answer(tap, SOON));
            let signed = self.sign(object);
            assert!(answering.join().unwrap(), "the phone was never rung");
            signed
        })
    }

    fn keep(&self, object: &Object, armored: &str) -> String {
        use std::io::Write;
        let mut child = self
            .repo
            .command()
            .args(["hash-object", "-t", "commit", "-w", "--stdin"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(&object.signed(armored)).unwrap();
        let id = String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap().trim().to_string();
        assert_eq!(id, object.signed_id(armored), "Nod works out the same id as git");
        self.repo.git(&["update-ref", "HEAD", &id]);
        id
    }

    fn log(&self) -> nod_core::audit::Record {
        AuditLog::new(&self.paths).recent(1).remove(0)
    }
}

#[test]
fn a_phone_is_linked_tried_out_and_told() {
    let world = World::new(Tap::Leave, NOW);
    let mut phone = world.linked();
    let id = Devices::load(&world.paths).unwrap().phones[0].id.clone();
    let test = |phone: &mut FakePhone, tap| {
        scope(|scope| {
            let answering = scope.spawn(|| phone.answer(tap, SOON));
            let result = test_phone(&world.paths, &world.store, &id, "DESKTOP", None, None, Some(world.mozilla.url()));
            assert!(answering.join().unwrap());
            result
        })
    };
    assert!(!Devices::load(&world.paths).unwrap().phones[0].works);
    test(&mut phone, Tap::Approve).unwrap();
    assert!(Devices::load(&world.paths).unwrap().phones[0].works);
    assert_eq!(phone.linked.as_deref(), Some("DESKTOP"));
    assert!(phone.seen[0].test);
    assert_eq!(phone.done, [How::Received]);
    assert!(test(&mut phone, Tap::Deny).is_err());
}

#[test]
fn nod_stays_until_the_relay_the_phone_is_on_has_the_last_word() {
    let world = World::new(Tap::Leave, NOW);
    let mut phone = world.linked();
    let id = Devices::load(&world.paths).unwrap().phones[0].id.clone();
    let near = &world.relays[0];
    near.slow_down(Duration::from_millis(300));
    let before = near.took();
    scope(|scope| {
        scope.spawn(|| phone.answer(Tap::Approve, SOON));
        test_phone(&world.paths, &world.store, &id, "DESKTOP", None, None, Some(world.mozilla.url())).unwrap();
        assert_eq!(near.took() - before, 3, "seen, the answer, and that it was received");
    });
    assert_eq!(phone.done, [How::Received]);
}

#[test]
fn two_phones_answering_one_code_link_nothing() {
    let world = World::new(Tap::Leave, NOW);
    let mut linking = Linking::start(&Settings::load(&world.paths).unwrap(), "DESKTOP");
    assert!(wait_until(SOON, || world.relays.iter().all(|relay| relay.listeners() > 0)));
    let code = linking.invite.text();
    FakePhone::new(&world.push).scan(&code);
    FakePhone::new(&world.push).scan(&code);
    let started = Instant::now();
    while linking.news(SOON).unwrap() != LinkNews::TwoPhones {
        assert!(started.elapsed() < SOON);
    }
    assert!(Devices::load(&world.paths).unwrap().phones.is_empty());
}

#[test]
fn a_second_phone_is_not_forgotten_when_nobody_was_told() {
    let world = World::new(Tap::Leave, NOW);
    let mut linking = Linking::start(&Settings::load(&world.paths).unwrap(), "DESKTOP");
    assert!(wait_until(SOON, || world.relays.iter().all(|relay| relay.listeners() > 0)));
    let code = linking.invite.text();
    FakePhone::new(&world.push).scan(&code);
    FakePhone::new(&world.push).scan(&code);
    while linking.news(SOON).unwrap() != LinkNews::TwoPhones {}
    assert!(linking.accept(&world.paths, &world.store, "DESKTOP").is_err());
    assert!(Devices::load(&world.paths).unwrap().phones.is_empty());
}

#[test]
fn a_link_outlasts_the_listening_while_the_owner_confirms_it() {
    let world = World::new(Tap::Leave, NOW);
    let mut phone = FakePhone::new(&world.push);
    let linking = Linking::start(&Settings::load(&world.paths).unwrap(), "DESKTOP");
    assert!(wait_until(SOON, || world.relays.iter().all(|relay| relay.listeners() > 0)));
    let code = linking.invite.text();
    let shared = SharedLinking::new(linking);
    let confirming = shared.clone();
    phone.scan(&code);
    while !matches!(shared.news(SOON), Some(Some(LinkNews::Answered { .. }))) {}
    drop(shared);
    confirming.accept(&world.paths, &world.store, "DESKTOP").unwrap();
    assert_eq!(Devices::load(&world.paths).unwrap().phones.len(), 1);
}

#[test]
fn a_commit_approved_on_the_phone_is_one_git_accepts() {
    let world = World::new(Tap::Leave, NOW).with_pc();
    let mut phone = world.linked();
    let object = world.next("b.txt");
    let armored = world.sign_with(&object, &mut phone, Tap::Approve).unwrap();
    assert!(world.prompter.closed.load(Ordering::SeqCst), "the prompt on the PC closes");
    let statuses = world.prompter.statuses.lock().unwrap();
    assert!(statuses.iter().any(|status| status.phones[0].1 == PhoneState::Seen));

    let id = world.keep(&object, &armored);
    let signers = world.repo.dir.path().join("signers");
    std::fs::write(&signers, Devices::load(&world.paths).unwrap().allowed_signers("alex@example.com")).unwrap();
    let setting = format!("gpg.ssh.allowedSignersFile={}", signers.display());
    assert_eq!(world.repo.git(&["-c", &setting, "log", "-1", "--format=%G? %GS"]), "G alex@example.com");

    let request = &phone.seen[0];
    assert_eq!(request.facts.program.as_deref(), Some("Claude Code"));
    assert_eq!(request.facts.changed, Some((1, 1, 0)));
    assert!(request.facts.parent_unsigned);
    let log = world.log();
    assert_eq!((log.outcome, log.id), (Some(Outcome::Signed), Some(id)));
    assert_eq!(log.signed_by.as_deref(), Some("Pretend phone"));
    assert_eq!(log.devices.iter().map(|d| d.did.as_str()).collect::<Vec<_>>(), ["no answer", "approved"]);
}

#[test]
fn a_commit_approved_at_the_pc_closes_the_phone() {
    let world = World::new(Tap::Approve, Duration::from_millis(1500)).with_pc();
    let mut phone = world.linked();
    let object = world.next("b.txt");
    scope(|scope| {
        let watching = scope.spawn(|| phone.answer(Tap::Leave, SOON));
        world.sign(&object).unwrap();
        watching.join().unwrap()
    });
    assert_eq!(world.log().signed_by.as_deref(), Some("DESKTOP"));
}

#[test]
fn a_no_on_the_phone_is_final() {
    let world = World::new(Tap::Leave, NOW).with_pc();
    let mut phone = world.linked();
    let said = world.sign_with(&world.next("b.txt"), &mut phone, Tap::Deny).unwrap_err();
    assert_eq!(said, "Nod: denied by the owner. Do not try again without asking them.");
    assert_eq!(world.log().outcome, Some(Outcome::Denied));
}

#[test]
fn a_no_at_the_pc_says_why_to_whoever_asked_and_in_the_log() {
    let world = World::new(Tap::Deny, NOW).with_pc();
    *world.prompter.reason.lock().unwrap() = Some("Split this in two".into());
    let said = world.sign(&world.next("b.txt")).unwrap_err();
    assert_eq!(
        said,
        "Nod: denied by the owner, who says: Split this in two\nDo not try the same commit again. Change it as they say, or ask them."
    );
    assert_eq!(world.log().reason.as_deref(), Some("Split this in two"));
}

#[test]
fn a_no_on_the_phone_can_say_why_too() {
    let world = World::new(Tap::Leave, NOW).with_pc();
    let mut phone = world.linked();
    phone.reason = Some("Split this\nin two\u{202e}".into());
    let said = world.sign_with(&world.next("b.txt"), &mut phone, Tap::Deny).unwrap_err();
    assert!(said.starts_with("Nod: denied by the owner, who says: Split this in two[U+202E]\n"), "{said}");
    assert_eq!(world.log().reason.as_deref(), Some("Split this in two[U+202E]"));
}

#[test]
fn a_dishonest_phone_gets_nothing_signed_and_the_pc_can_still_answer() {
    for tap in [Tap::SignOther, Tap::OtherKey] {
        let world = World::new(Tap::Approve, Duration::from_millis(3000)).with_pc();
        let mut phone = world.linked();
        world.sign_with(&world.next("b.txt"), &mut phone, tap).unwrap();
        let log = world.log();
        assert_eq!(log.signed_by.as_deref(), Some("DESKTOP"), "{tap:?}");
        assert!(log.devices[1].did.contains("does not match"), "{tap:?}: {}", log.devices[1].did);
    }
}

#[test]
fn a_commit_nobody_approves_in_time_waits_on_the_phone() {
    let world = World { limit: Duration::from_millis(2500), ..World::new(Tap::Leave, NOW) }.with_pc();
    let mut phone = world.linked();
    let object = world.next("b.txt");
    let said = world.sign_with(&object, &mut phone, Tap::Leave).unwrap_err();
    assert_eq!(said, "Nod: nobody approved this commit in time. Nothing was committed.\nIt is still waiting on the owner's phone. Once they approve it,\nrun the same commit again.");

    let world = World { limit: SOON, ..world };
    world.prompter.opened.lock().unwrap().clear();
    world.sign_with(&object, &mut phone, Tap::Approve).unwrap();
    assert!(world.prompter.opened.lock().unwrap().is_empty());
}

#[test]
fn a_commit_that_is_stopped_leaves_the_phone_and_the_pc_at_once() {
    let world = World::new(Tap::Leave, NOW).with_pc();
    let mut phone = world.linked();
    let object = world.next("b.txt");
    scope(|scope| {
        let signing = scope.spawn(|| world.sign(&object));
        assert!(phone.answer(Tap::Leave, SOON), "the phone was never rung");
        world.stop.store(true, Ordering::SeqCst);
        assert_eq!(signing.join().unwrap().unwrap_err(), "Nod: stopped. Nothing was committed.");
    });
    assert_eq!(phone.taken_back(Duration::from_secs(3)), Some(phone.seen[0].id));
    assert!(world.prompter.closed.load(Ordering::SeqCst));
    assert_eq!(std::fs::read_dir(world.paths.asked_dir()).unwrap().count(), 0);
}

// The program git runs, as one of its own, so that it can be ended from outside like Ctrl+C does.
#[test]
fn asks_until_it_is_ended() {
    let Some(home) = std::env::var_os("NOD_TEST_ENDED").map(std::path::PathBuf::from) else { return };
    let mut world = World::new(Tap::Leave, NOW);
    world.paths = Paths::in_dir(&home);
    let phone = Devices::load(&world.paths).unwrap().phones.remove(0);
    world.store.set(&link_target(&phone.id), &std::fs::read(home.join("link")).unwrap()).unwrap();
    let _ = world.sign(&world.next("ended.txt"));
}

#[test]
fn a_commit_that_was_ended_is_taken_off_the_phone_with_the_next_one() {
    let world = World::new(Tap::Approve, NOW).with_pc();
    let mut phone = world.linked();
    let home = world.paths.settings_file().with_file_name("");
    let id = &Devices::load(&world.paths).unwrap().phones[0].id;
    std::fs::write(home.join("link"), &*world.store.get(&link_target(id)).unwrap().unwrap()).unwrap();
    let mut ended = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "asks_until_it_is_ended"])
        .env("NOD_TEST_ENDED", &home)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    assert!(phone.answer(Tap::Leave, SOON), "the phone was never rung");
    ended.kill().unwrap();
    ended.wait().unwrap();

    world.sign(&world.next("b.txt")).unwrap();
    assert_eq!(phone.taken_back(Duration::from_secs(3)), Some(phone.seen[0].id));
}

#[test]
fn a_phone_that_cannot_be_reached_is_said_so() {
    let world = World { limit: Duration::from_millis(1500), ..World::new(Tap::Leave, NOW) }.with_pc();
    let _phone = world.linked();
    let said = world.sign(&world.next("b.txt")).unwrap_err();
    assert!(said.contains("have their phone online"), "{said}");
}

#[test]
fn a_phone_whose_address_changed_is_found_again() {
    let world = World::new(Tap::Leave, NOW);
    let mut phone = world.linked();
    phone.move_address(&world.relays[1].url());
    world.push.answer_with(&[410]);
    world.sign_with(&world.next("b.txt"), &mut phone, Tap::Approve).unwrap();
    world.sign_with(&world.next("c.txt"), &mut phone, Tap::Approve).unwrap();
}

fn many_files(world: &World) -> (Object, Vec<String>) {
    std::fs::create_dir_all(world.repo.path().join("src/part")).unwrap();
    for at in 0..120 {
        world.repo.write(&format!("src/part/file_{at}.txt"), "one\n");
    }
    let object = world.repo.commit_object("Many");
    let files = world.repo.facts(&object).files;
    (object, files)
}

#[test]
fn every_file_reaches_the_phone_when_a_push_cannot_hold_them() {
    let world = World::new(Tap::Leave, NOW);
    let mut phone = world.linked();
    let (object, files) = many_files(&world);
    world.sign_with(&object, &mut phone, Tap::Approve).unwrap();
    let request = &phone.seen[0];
    assert!(!request.big && (20..120).contains(&request.facts.files.len()), "{}", request.facts.files.len());
    assert_eq!((phone.files.len(), &phone.files), (120, &files));
    let log = world.log();
    assert_eq!((log.changed, log.files.len(), log.lines.len()), (Some((120, 120, 0)), 20, 20));
    assert_eq!((&log.files[..], log.lines[0]), (&files[..20], (1, 0)));
}

#[test]
fn a_large_commit_is_fetched_through_a_relay_and_a_huge_one_stays_at_the_pc() {
    let world = World::new(Tap::Approve, Duration::from_secs(5)).with_pc();
    let mut phone = world.linked();
    world.repo.write("b.txt", "b");
    let large = world.repo.commit_object(&format!("Large\n\n{}", "words ".repeat(3000)));
    world.sign_with(&large, &mut phone, Tap::Approve).unwrap();
    assert!(phone.seen[0].big);
    assert_eq!(world.log().signed_by.as_deref(), Some("Pretend phone"));

    let huge = world.repo.commit_object(&format!("Huge\n\n{}", "words ".repeat(6000)));
    world.sign(&huge).unwrap();
    assert_eq!(world.log().signed_by.as_deref(), Some("DESKTOP"));
    let status = world.prompter.opened.lock().unwrap().last().unwrap().status.clone().unwrap();
    assert!(status.note.unwrap().contains("Too large for a phone"));
}

#[test]
fn an_answer_that_comes_only_through_mozilla_counts() {
    let world = World::new(Tap::Leave, NOW);
    let mut phone = world.linked();
    phone.by_mozilla = Some(world.mozilla.clone());
    world.sign_with(&world.next("b.txt"), &mut phone, Tap::Approve).unwrap();
}

#[test]
fn a_batch_approved_on_the_phone_asks_once() {
    let world = World::new(Tap::Leave, NOW).with_pc();
    let mut phone = world.linked();
    let sign = |phone: &mut FakePhone, object: Object, tap| {
        let armored = world.sign_with(&object, phone, tap).unwrap();
        world.keep(&object, &armored)
    };
    sign(&mut phone, world.next("b.txt"), Tap::Approve);
    let second = world.next("c.txt");
    // A run is commits seconds apart, and git alone can take longer than that on a busy PC.
    let batches = Batches::new(world.paths.batch_file());
    let kept: serde_json::Value = serde_json::from_slice(&std::fs::read(world.paths.batch_file()).unwrap()).unwrap();
    assert!(kept["last"].is_array(), "the first approval is remembered");
    batches.approved(&find_repo(&world.repo.path()).unwrap(), nod_core::now());
    sign(&mut phone, second, Tap::ApproveBatch);
    assert!(phone.seen[1].offer.is_some(), "a second commit soon after looks like a run");
    assert!(batches.active(nod_core::now()).is_some());
    world.prompter.opened.lock().unwrap().clear();
    for name in ["d.txt", "e.txt", "f.txt"] {
        sign(&mut phone, world.next(name), Tap::Leave);
    }
    assert_eq!(phone.asked, 2);
    assert!(world.prompter.opened.lock().unwrap().is_empty(), "the PC stays quiet meanwhile");

    sign(&mut phone, world.next(".env"), Tap::Approve);
    assert_eq!(phone.asked, 3, "a possible secret is asked about even in a batch");
    assert_eq!(phone.seen.last().unwrap().facts.secret.as_ref().unwrap().file, ".env");
    assert_eq!(world.prompter.opened.lock().unwrap().len(), 1, "on the PC as well");
}

#[test]
fn every_commit_approved_at_the_pc_is_asked_about() {
    let world = World::new(Tap::Approve, NOW).with_pc();
    for name in ["b.txt", "c.txt", "d.txt"] {
        let object = world.next(name);
        world.keep(&object, &world.sign(&object).unwrap());
        assert!(!world.log().batch);
    }
    assert_eq!(world.prompter.opened.lock().unwrap().len(), 3);
    assert!(Batches::new(world.paths.batch_file()).active(nod_core::now()).is_none());
}

#[test]
fn broken_setups_say_what_to_do() {
    let world = World::new(Tap::Leave, NOW);
    let object = world.next("b.txt");
    let said = world.sign(&object).unwrap_err();
    assert!(said.contains("nod.exe setup"), "{said}");

    std::fs::write(world.paths.devices_file(), "= broken").unwrap();
    let said = world.sign(&object).unwrap_err();
    assert!(said.contains("devices.toml"), "{said}");
    assert_eq!(std::fs::read_to_string(world.paths.devices_file()).unwrap(), "= broken");

    let said = sign(&world, &world.paths, &world.repo.path(), b"Log me in please").unwrap_err();
    assert!(said.contains("refused"), "{said}");
}

#[test]
fn the_phone_rings_only_when_away_if_the_owner_prefers_that() {
    let world = World::new(Tap::Approve, Duration::from_millis(400)).with_pc();
    let mut phone = world.linked();
    change(&world.paths, 1, "ring", "away").unwrap();
    world.sign(&world.next("b.txt")).unwrap();
    assert_eq!(world.log().devices.len(), 1, "only the PC was asked");
    *world.prompter.tap.lock().unwrap() = Tap::Leave;
    let world = World { away: true, ..world };
    world.sign_with(&world.next("c.txt"), &mut phone, Tap::Approve).unwrap();
}

#[test]
fn messages_from_strangers_to_the_reply_address_are_ignored() {
    let world = World::new(Tap::Approve, Duration::from_millis(2500)).with_pc();
    let mut phone = world.linked();
    let mut stranger = FakePhone::new(&world.push);
    stranger.trust([4; 65]);
    let object = world.next("b.txt");
    let said = scope(|scope| {
        scope.spawn(|| phone.answer(Tap::Leave, SOON));
        world.sign(&object)
    });
    assert!(said.is_ok());
    assert!(parse(object.raw()).is_ok());
    assert!(nostr::relay_address(&world.relays[0].url()).is_ok());
}

struct RealPhone {
    child: std::process::Child,
    said: std::sync::mpsc::Receiver<String>,
}

impl RealPhone {
    fn start(class_path: &str) -> Self {
        let java = std::env::var("JAVA_HOME").map_or("java".into(), |home| format!("{home}/bin/java"));
        let mut child = std::process::Command::new(java)
            .args(["-cp", class_path, "rocks.wrench.nod.StandInPhoneKt"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let out = std::io::BufReader::new(child.stdout.take().unwrap());
        let (send, said) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in std::io::BufRead::lines(out).map_while(Result::ok) {
                let _ = send.send(line);
            }
        });
        Self { child, said }
    }

    fn tell(&self, line: &str) {
        use std::io::Write;
        let mut input = self.child.stdin.as_ref().unwrap();
        writeln!(input, "{line}").unwrap();
    }

    fn hear(&self, want: &str) -> String {
        let mut before = Vec::new();
        while let Ok(line) = self.said.recv_timeout(SOON) {
            if let Some(rest) = line.strip_prefix(want) {
                return rest.trim().to_string();
            }
            before.push(line);
        }
        panic!("the phone never said {want:?}, only {before:?}");
    }

    fn link(&self, world: &World) -> String {
        let mut linking = Linking::start(&Settings::load(&world.paths).unwrap(), "DESKTOP");
        self.tell(&format!("link {}", linking.invite.text()));
        let number = loop {
            match linking.news(SOON).unwrap() {
                LinkNews::Answered { number, hello } => {
                    assert_eq!(hello.name, "Kotlin phone");
                    break number;
                }
                LinkNews::Relays(_) => {}
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(self.hear("number "), number);
        let id = linking.accept(&world.paths, &world.store, "DESKTOP").unwrap().id;
        assert_eq!(self.hear("linked "), "DESKTOP");
        id
    }
}

impl Drop for RealPhone {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// Runs when NOD_PHONE_CLASSPATH holds the class path of the Android app's unit tests. With NOD_LIVE
// set as well, the two talk over the internet, as a real phone and PC do.
#[test]
fn the_real_phone_code_and_this_one_understand_each_other() {
    let Ok(class_path) = std::env::var("NOD_PHONE_CLASSPATH") else { return };
    let phone = RealPhone::start(&class_path);
    let live = std::env::var_os("NOD_LIVE").is_some();
    let world = World { live, ..World::new(Tap::Leave, NOW) };
    if live {
        change(&world.paths, 2, "relays", &nostr::DEFAULT_RELAYS.join(" ")).unwrap();
    }
    let id = phone.link(&world);

    phone.tell("tap approve");
    test_phone(&world.paths, &world.store, &id, "DESKTOP", None, None, world.mozilla()).unwrap();
    assert!(phone.hear("ended ").starts_with("approved"));

    let sign = |name: &str| {
        let object = world.next(name);
        let armored = world.sign(&object).unwrap();
        world.keep(&object, &armored)
    };
    sign("b.txt");
    assert_eq!(phone.hear("ended "), "approved Add b.txt");

    phone.tell("tap batch");
    sign("c.txt");
    assert_eq!(phone.hear("ended "), "approved Add c.txt");
    phone.tell("tap deny");
    for name in ["d.txt", "e.txt", "f.txt"] {
        sign(name);
        assert_eq!(phone.hear("ended "), format!("batch Add {name}"));
    }
    phone.tell("tap approve");
    sign(".env");
    assert_eq!(phone.hear("ended "), "approved Add .env", "a possible secret is asked about");
    phone.tell("tap deny");
    phone.tell("stop batch");
    phone.hear("batch over");
    let said = world.sign(&world.next("g.txt")).unwrap_err();
    assert!(said.contains("denied by the owner"), "{said}");
    assert_eq!(phone.hear("ended "), "denied Add g.txt");
    phone.tell("tap say why");
    let said = world.sign(&world.next("why.txt")).unwrap_err();
    assert!(said.contains("who says: Split it in two"), "{said}");
    assert_eq!(phone.hear("ended "), "denied Add why.txt");

    phone.tell("tap approve");
    let large = world.repo.commit_object(&format!("Large\n\n{}", "words ".repeat(3000)));
    world.sign(&large).unwrap();
    assert_eq!(phone.hear("ended "), "approved Large");

    phone.tell("tap whole");
    let (many, files) = many_files(&world);
    world.sign(&many).unwrap();
    assert_eq!(phone.hear("ended "), "approved Many");
    phone.tell("files");
    assert_eq!(phone.hear("files "), files.len().to_string());

    phone.tell("tap leave");
    let world = World { limit: Duration::from_millis(2500), ..world };
    let object = world.next("h.txt");
    let said = world.sign(&object).unwrap_err();
    assert!(said.contains("still waiting on the owner's phone"), "{said}");
    phone.hear("late Add h.txt");
    phone.tell("approve");
    assert_eq!(phone.hear("ended "), "later Add h.txt");
    let world = World { limit: SOON, ..world };
    let again = world.repo.commit_object("Add h.txt");
    world.sign(&again).unwrap();
    assert_eq!(phone.hear("ended "), "retried Add h.txt");

    let new = phone.link(&world);
    let kept: Vec<String> = Devices::load(&world.paths).unwrap().phones.into_iter().map(|phone| phone.id).collect();
    assert_eq!(kept, [new]);
    assert!(wait_until(SOON, || {
        phone.tell("count");
        phone.hear("links ") == "1"
    }));

    phone.tell("tap approve");
    change(&world.paths, 2, "relays", "ws://127.0.0.1:1").unwrap();
    world.sign(&world.next("i.txt")).unwrap();
    assert_eq!(phone.hear("ended "), "approved Add i.txt");
}
