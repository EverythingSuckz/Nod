<p align="center"><img src="installer/logo.png" width="96" alt=""></p>
<h1 align="center">Nod</h1>
<p align="center"><b>Your agent writes the code. You give the nod.</b><br>Sign every commit on your PC or your phone, and only when you say yes.</p>
<p align="center">
  <img src="assets/prompt.png" width="480" align="middle" alt="Nod on the PC, showing a commit with Approve and Deny">&nbsp;&nbsp;
  <img src="assets/phone.png" width="285" align="middle" alt="The same commit on the phone, in a card over the home screen">
</p>

Coding agents commit in your name. With Nod, every commit waits for you: approve
it with Windows Hello, or with your fingerprint on your phone, from any network.
Say no, or nothing, and there is no commit.

- **Keys that stay put.** They are made in your devices' secure hardware and
  cannot be copied out.
- **No account, no server.** What travels between PC and phone is sealed.
- **Verified on GitHub**, whichever device said yes.

> [!NOTE]
> **Coming from GPG?** Same git commands, same Verified badge. But GPG remembers
> your passphrase, so for a while any program can sign as you. Nod asks you
> instead. Someone has to say yes, so it is not for servers.

## Download

| System | Processor | |
|---|---|---|
| Windows 11 | x64 (most PCs) | [Download](../../releases/latest/download/Nod-windows-x64-setup.exe) |
| Windows 11 | ARM64 | [Download](../../releases/latest/download/Nod-windows-arm64-setup.exe) |
| Android 12 or newer | ARM64 (most phones) | [Download](../../releases/latest/download/Nod-android-arm64.apk) |
| Android 12 or newer | ARMv7 (older phones) | [Download](../../releases/latest/download/Nod-android-armv7.apk) |

The Windows installer is not signed yet. If Windows warns about it, choose
**More info**, then **Run anyway**.

## Set up

1. Open Nod on the PC and choose **Set up this PC**.
2. Choose **Link a phone** and scan the code with the Nod app.
3. Choose **Sign in to GitHub**, so your commits show as Verified.

That is all. The [guide](GUIDE.md) has the rest: approving a whole rebase at
once, the command line, undoing it, and what Nod can and cannot protect.

## Build

```powershell
.\scripts\cargo.ps1 build --release
```

The [guide](GUIDE.md#build) says what you need. The phone app is in
[`android/`](android/README.md).

## How it works

Git asks Nod to sign each commit. Nod asks you on the PC and on every linked
phone at once, and the first answer counts. The device you approve on makes the
signature with its own key, and Nod checks it before handing it to git.

```mermaid
sequenceDiagram
    participant Git as Git or an agent
    participant PC as Nod on the PC
    participant Net as Push and relays
    participant Phone as Nod on the phone
    Git->>PC: Sign this commit
    PC->>PC: Ask you here
    PC->>Net: The request, sealed
    Net->>Phone: Ring
    Phone->>Phone: You approve
    Phone->>Net: The signature, sealed
    Net->>PC: The signature, sealed
    PC->>PC: Check it
    PC->>Git: The signed commit
```

The push services and relays in between are run by others and see only sealed
bytes. The whole picture, with everything that is kept and where:

<p align="center"><img src="assets/how-it-works.png" width="900" alt="A drawing of the parts of Nod: the PC, the services in between and the phone"></p>

## Licence

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
