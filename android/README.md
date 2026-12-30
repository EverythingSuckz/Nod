# Nod for Android

The phone half of [Nod](../README.md). It shows you a commit that your PC wants
to make and, if you approve, signs it with a key that never leaves the phone.
One phone can be linked with several PCs.

## Build

Needs JDK 17 and the Android SDK (platform 36). The app runs on Android 12 or
newer.

```powershell
cd android
.\gradlew.bat :app:assembleDebug
```

There is one APK for each kind of processor in `app\build\outputs\apk\debug`. A
debug build installs as an app of its own, "Nod debug", so it never touches the
keys or links of the real one.

For a release build, describe your signing key in `keystore.properties`
(`storeFile`, `storePassword`, `keyAlias`, `keyPassword`) and run
`:app:assembleRelease`. The file is git-ignored.

There is no Firebase project to set up. Requests arrive by standard Web Push
through Google Play services. On a phone without those, an installed
[UnifiedPush](https://unifiedpush.org) app carries them instead.

## What each permission is for

| Permission | Why |
|---|---|
| Internet | Sending the answer to the relays |
| Notifications | Showing a request |
| Camera | Scanning the code on the PC; asked for when you first scan. Frames are read on the phone and never stored or sent |
| Biometric | The fingerprint check that lets the key sign |
| Wake lock | Finishing an answer while the screen is off, for 15 seconds at most |
| Full-screen intent | Opening the request over the lock screen |
| Display over other apps | The optional floating card; asked for only when you turn it on |
| Foreground service | Keeps the floating card up for the life of one request |

## Do Not Disturb

Do Not Disturb and Bedtime mode hide a request completely, even from the list of
notifications. The app says so while that is happening. To let requests through,
open Settings in the app, choose Show in Do Not Disturb, and turn on "Override Do
Not Disturb" in the screen that opens.

## How it protects a signature

- Every key is made inside the Android Keystore, in StrongBox when the phone
  has one, and cannot be copied out.
- The **commit key** signs once, straight after your fingerprint, and at no
  other time. That is the hardware's rule, not the app's, so a taken-over app
  cannot sign by itself. You can let the screen lock stand in for the
  fingerprint.
- The **batch key** signs for up to 30 minutes after such a check. Nod uses it
  only for the commits of a batch you approved and for the next try of a commit
  you approved late. It checks each commit itself and does not rely on what the
  PC says about it. A rebase's batch ends with its last commit.
- The commit on screen is read from the bytes that get signed. What the PC adds,
  such as the program's name and the number of files, is set apart as coming
  from the PC.
- Each link has a key of its own, which opens only that PC's requests.
- A phone with no screen lock cannot be linked. Removing the screen lock later
  destroys the signing keys; the app says so and asks you to link again.
- Nothing is backed up or moved to a new phone.

## Tests

```powershell
.\gradlew.bat :app:testDebugUnitTest            # on this computer
.\gradlew.bat :app:connectedDebugAndroidTest    # on a phone, with the debug app
```

The first set covers linking, answering, batches and late approvals against a
relay and push service inside the tests, and checks the bytes in
`..\protocol\vectors.json` that the PC's tests check too. `StandInPhone.kt` is
the app without a screen; the PC's tests can run it as a phone.

Debug builds only: a `nod://link` address and a broadcast can stand in for the
camera and for a push, and plain connections to this same device are allowed.
Release builds have none of these.
