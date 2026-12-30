# Guide

- [How it works](#how-it-works)
- [Set up](#set-up)
- [Before you answer](#before-you-answer)
- [When nobody answers](#when-nobody-answers)
- [Several commits at once](#several-commits-at-once)
- [What it protects, and what it does not](#what-it-protects-and-what-it-does-not)
- [How the phone and the PC reach each other](#how-the-phone-and-the-pc-reach-each-other)
- [Command line](#command-line)
- [Files](#files)
- [Build](#build)

## How it works

Git can sign commits with an SSH key instead of GPG. Nod gives each of your
devices a key of its own, made inside the hardware that also keeps your
fingerprint safe. The key cannot be copied out, and it signs only after that
hardware has checked that it is you.

1. Git asks Nod to sign a commit.
2. Nod shows the commit on the PC and sends it, sealed, to every linked phone.
3. The first device to answer decides. The device that approves signs the
   commit it showed, so nothing can be swapped in between.
4. Nod checks the signature and hands it to git.

Nod adds each device's public key to your GitHub account when you sign in there.
From then on your commits show as Verified, whichever device signed them.

## Set up

You need Windows 11 and git 2.34 or newer. The phone needs Android 12 or newer,
with Google Play services or a UnifiedPush app.

The installer is one window: pick a folder if you like and choose Install. It
needs no admin rights and opens Nod when it is done.
It is not signed yet. If Smart App Control is on, Windows blocks it for good.

The first time it opens, Nod leads you through the rest, one thing at a time:

1. Choose Set up this PC. Nod makes a key and points git at itself. Windows
   saves the key as a passkey; if it asks where, choose this PC. To approve only
   from the phone, choose Only use my phone.
2. Choose Link a phone and scan the code with the Nod app. Both screens show a
   number. If it is the same one, choose Same number on the PC. Nod then sends
   the phone a test commit. Not now leaves this step for later.
3. Choose Sign in to GitHub and type the code Nod shows you there. GitHub asks
   whether Nod may manage your SSH signing keys, and Nod adds the ones that are
   missing. It keeps nothing of the sign-in.

A phone has two keys of its own, one for single commits and one for batches. If
you link one after signing in to GitHub, Nod offers to sign in once more to add
them. To add a key yourself instead, open the device on the Devices page and
choose Add by hand.

### Take a device out

Open it on the Devices page and choose Unlink. Its keys stay on GitHub, because
the phone keeps them too and uses them again when you link it again. If you will
not, choose **Remove from GitHub** in the warning at the top of that page. That
takes one more sign-in with a code, since Nod keeps none. Commits GitHub has
already shown as Verified stay that way.

### Undo it

To undo it, switch Nod off at the top of the Settings page or run
`nod uninstall`. Git's settings go back to what they were.

**Start over** on the Settings page goes further: it also erases this PC's key,
the linked phones, the settings and the activity, and shows the setup again.

Removing Nod under Windows Settings > Apps > Installed apps puts git back first
and then deletes the programs. Your settings stay in `%APPDATA%\Nod`.

### Update

Nod looks for a new version when you open it. Choose **Update** on its first page,
on the PC and on the phone. On the PC it replaces itself and opens again. On the
phone Android asks you first, and the first time it also asks whether Nod may
install apps. Play Protect may offer to scan it. Your keys, links and settings
stay.

A newer installer from the releases page does the same. A commit that is waiting
for an answer at that moment is not made.

### Make GitHub insist on it

A program can always run `git commit --no-gpg-sign`, and nothing on your PC can
truly prevent that. GitHub can: turn on **Require signed commits** for the
branch, and it refuses commits you did not approve. The Settings page links
there. Nod's prompt also says when a commit builds on an unsigned one.

`nod check` lists the commits in your name that did not come through Nod, among
those not pushed yet. It fails if there are any, so a script can use it to guard
a push.

## Before you answer

On the PC, click the list of files to read every change in the commit. They come
from the files that would be signed, not from what the tool says it did, and
nothing in the repository's settings can hide one quietly.

Both screens warn when a commit seems to hold a password, key or token, and when
it changes a GitHub workflow. The warning goes by file names and the usual look
of keys, so no warning is no promise.

To say why not, choose the speech bubble beside Deny, on the PC or on the phone,
and type a line. Whoever asked gets it as the answer, so an agent can fix the
commit and try again. The phone has to be unlocked for that.

## When nobody answers

You have 110 seconds. After that git stops with a message that says so, and
nothing is committed. The request stays on the phone for 30 minutes. Approve it
late, and the next try of the same commit is signed without asking again.

Swiping the phone's card up, or its cross, only puts the card away. The PC keeps
waiting, and the request stays at the top of the phone's notifications.

Cancel the commit itself with Ctrl+C, and the request goes away on the PC and on
the phone. When an agent is stopped, the phone may keep it until the next commit.

If the phone cannot be reached, the PC still works, and the other way round.
Git's output always says what went wrong.

## Several commits at once

A rebase makes git sign every commit again. Nod sees that and offers to approve
them together on the phone: "Include all 10 in this rebase". A tool that commits
in a loop gets the same offer from its second commit, for up to 25.

An open batch covers only commits that build on the ones it already signed. A
commit on another branch or in another repository asks as usual, and so does one
that may hold a secret. A rebase's batch ends with the rebase. Any batch ends
after 15 minutes, when a run has been quiet for 30 seconds, or when you stop it
on the Home page, on the phone, or with `nod end-batch`.

At the PC, Windows Hello asks for each commit.

## What it protects, and what it does not

- No secret for a program to steal. The keys stay in the hardware.
- No file that approves anything. A key a program writes into Nod's files is one
  GitHub does not know.
- The phone signs exactly the commit it showed you.
- A hostile program running as you can still draw a fake prompt on the PC and
  talk you into using Hello for a different commit. If you distrust what runs on
  the PC, approve on the phone.
- Such a program can also add that key and wait for you to sign in to GitHub from
  Nod, which adds every device on the Devices page. Unlink any you do not know
  first.
- Updates come from this repository's releases, and Nod checks each file against
  the checksum GitHub gives for it. That stops a damaged or swapped download, not
  somebody who can publish here. Android also refuses an app signed with another key.

## How the phone and the PC reach each other

| Way | Carried by |
|---|---|
| PC to phone | Web Push, through Google's push service |
| Phone to PC | Five public [Nostr](https://nostr.com) relays and Mozilla's push service, all at once. The first to arrive counts |

Everything is sealed between the two devices (HPKE, RFC 9180). The services in
between see that something was sent, when, and roughly how large it was, never
what it says or whose it is. They can hold a message back, but not read or forge
one.

**Relays** on the Settings page lists them by name and shows which ones answer.
To use others, or your own, type their addresses there. Any standard Nostr relay
works, and linked phones learn the new list by themselves.

The code you scan holds public keys and a secret that works once. A photo of it
is of no use afterwards, and while you link, the number on both screens gives
away anyone who got there first.

## Command line

The installer puts the programs in `%LOCALAPPDATA%\Programs\Nod` and leaves your
PATH alone. Add that folder to it to use `nod` as below.

```powershell
nod status                        # how Nod is set up
nod install                       # point git at Nod
nod uninstall                     # put git back as it was
nod keys                          # the public keys to add to GitHub
nod phone test                    # send a test commit to the phone
nod phone unlink
nod end-batch                     # ask again for every commit
nod check                         # commits not pushed yet that did not come through Nod
nod check main..my-branch         # the same for the commits you name
nod settings --page devices       # home, devices, activity or settings

nod config set limit_secs 110     # how long to wait, 30 to 600
nod config set ring always        # or away: only when this PC is locked or idle
nod config set relays "wss://one.example wss://two.example"   # empty: the ones Nod comes with
nod config set dark_mode system   # or on, off
```

Some tools give git two minutes to finish. A `limit_secs` above 110 may outlast
them.

## Files

| What | Where |
|---|---|
| Settings | `%APPDATA%\Nod\settings.toml` |
| Linked devices and their public keys | `%APPDATA%\Nod\devices.toml` |
| What git's settings were before | `%APPDATA%\Nod\install.toml` |
| Activity | `%LOCALAPPDATA%\Nod\activity.jsonl` |
| The PC's half of each link | Credential Manager, `Nod/link/...` |

Set `NOD_HOME` to keep the files somewhere else, for trying things out.

## Build

You need Rust, the Visual Studio Build Tools with the C++ workload, and git.

```powershell
.\scripts\cargo.ps1 build --release
```

`scripts\cargo.ps1` is cargo with a working MSVC environment loaded. The
programs are `nod.exe` and `nod-sign.exe` in `target\release`.
`scripts\deploy.ps1` builds them, waits for a commit that is being asked about,
closes any open Nod window, and puts them in `bin`, or in the folder given with
`-Destination`.

`scripts\installer.ps1` builds the installer into `target\installer`. It also
needs [Inno Setup 6.6](https://jrsoftware.org/isinfo.php) or newer.
`scripts\test-installer.ps1` then installs, updates and removes it in a throwaway
folder.

The Android app is in [`android/`](android/README.md).

| Folder | Holds |
|---|---|
| `crates/nod-protocol` | Reading commits, signatures, sealing, messages, batches. No Windows code |
| `crates/nod-core` | Asking every device at once, linking, settings, the log. No Windows code |
| `crates/nod-windows` | Hello keys, Credential Manager, finding the calling program |
| `crates/nod-sign` | The helper git runs |
| `crates/nod-app` | The window, the prompt and the command line |
| `protocol/vectors.json` | Fixed inputs and outputs that the PC and the phone code both check |

### Tests

```powershell
.\scripts\cargo.ps1 test --workspace
```

These use real `git`, and relays and push services that run inside the tests.
One test runs the Android app's own code against the PC's. It is skipped unless
`NOD_PHONE_CLASSPATH` holds the class path of the app's unit tests. With
`NOD_LIVE=1` too, the two talk through the public relays.

### Release

The version is in `Cargo.toml`, for the PC and the phone alike. Pushing a tag
named after it, such as `v0.1.0`, builds and publishes everything.
The Android build is signed with the key in the secrets `ANDROID_KEYSTORE`
(`nod-release.jks` as base64) and `ANDROID_KEYSTORE_PROPERTIES`.
`scripts\winget.ps1` then writes the manifest for winget.

### Licences

The libraries inside Nod keep their own licences. They are listed in
[`installer/NOTICES.txt`](installer/NOTICES.txt) for Windows and in
[`notices.txt`](android/app/src/main/assets/notices.txt) for Android. When a
library changes, `scripts\notices.ps1` writes both again.
