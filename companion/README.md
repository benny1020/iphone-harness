# iPhone Harness Media

This optional iOS app gives the USB harness access to the front or rear camera and microphone with the phone owner's permission. It takes JPEG photos, records AAC audio and records QuickTime video. It shows active capture in the app.

## Install on an iPhone

1. Open `HarnessMedia.xcodeproj` in Xcode. Select the HarnessMedia target and your signing team under Signing & Capabilities. Choose an available bundle identifier if your team needs a different one.
2. Connect your iPhone, enable Developer Mode if prompted, select it as the run destination and run the app. The iPhone requires a development-signed build.
3. Open the app, allow the camera and microphone you want to use, and tap **Enable USB control**. Keep the app in the foreground.
4. Run a `media` command on the Mac and type the eight-digit code displayed on the phone into the terminal prompt.

```bash
iphone-harness media status
iphone-harness media photo --camera back --output photo.jpg
iphone-harness media audio --seconds 10 --output audio.m4a
iphone-harness media video --camera front --microphone --seconds 10 --output video.mov
iphone-harness media stop
```

Recordings run for 1 to 120 seconds. Run `media stop` while the recording command is still running, or tap **Stop recording** in the app, to finish early. A video includes audio when you add `--microphone`. Local output paths must be new files.

The session expires after 10 minutes or when the app leaves the foreground. Use **Disable USB control** to end it immediately. The app listens on the phone's loopback interface, and the Rust backend reaches it through the trusted USB connection.

## Apple Continuity Camera

On macOS 14 or later, `--via continuity` uses the iPhone sources exposed by macOS. The host builds its native Swift helper on first use. [Apple's Continuity Camera setup](https://support.apple.com/en-us/102546)

```bash
iphone-harness media status --via continuity
iphone-harness media photo --via continuity --output photo.jpg
iphone-harness media audio --via continuity --seconds 10 --output audio.m4a
iphone-harness media video --via continuity --microphone --seconds 10 --output video.mov
iphone-harness media stop --via continuity
```

This route uses Apple's rear camera source and macOS camera and microphone authorization. The host matches the iPhone sources from AVFoundation before it captures. The USB companion provides the front camera selector and its own foreground session controls.

## Build check

```bash
xcodebuild -project companion/HarnessMedia.xcodeproj -scheme HarnessMedia \
  -sdk iphonesimulator -destination 'generic/platform=iOS Simulator' \
  CODE_SIGNING_ALLOWED=NO build
```

CI builds the unsigned app for both the simulator and the iPhone SDK and checks the privacy usage strings. Capture and USB forwarding require a development-signed build on an iPhone.
