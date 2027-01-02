<h1 align="center">iPhone Harness</h1>

<p align="center"><strong>Record and replay UI checks on a real iPhone.</strong></p>

<p align="center">
  <b>English</b> · <a href="README.ko.md">한국어</a><br>
  <a href="#capabilities">All features</a> · <a href="#real-device-demo">Watch demo</a> · <a href="https://github.com/benny1020/iphone-harness/releases">Download</a> · <a href="#connect-an-agent">MCP</a>
</p>

## Capabilities

CLI tools also appear in the local MCP tool list unless the table specifies a separate command. Run `iphone-harness tools` and `iphone-harness describe <tool>` for the exact schemas. Run `iphone-harness call iphone_capabilities` to check the services advertised by the selected phone.

| Area | What you can do | Where |
| --- | --- | --- |
| Studio | Live USB screen, pause/resume, tap/hold/drag, app launcher, keys and buttons, OCR, PNG export, flow recording/replay and JSON export | `studio`, `studio --demo` |
| Devices | Enumerate USB devices, pin a specific device, check model and iOS version, read battery and storage values the device exposes | `status`, `doctor`, `iphone_list_devices`, `iphone_device_details`, `iphone_capabilities` |
| Screen | Capture full or cropped PNGs. Read visible text, positions and confidence. Wait for exact text to appear or disappear | `iphone_screenshot`, `observe`, `iphone_list_elements`, `iphone_wait_for` |
| Touch | Tap or repeat a tap, hold, swipe, drag, pinch with up to five contacts, tap a visible label, or scroll to an exact label | `iphone_tap`, `iphone_gesture`, `iphone_tap_text`, `iphone_scroll_to_text` |
| Buttons and keyboard | Home, lock, volume and media buttons. Printable US-layout text, Return, Backspace, Tab and arrows | `iphone_press_button`, `iphone_press_key`, `iphone_type_text` |
| Rotation | Ask the device to turn left or right 90°. The tool reports the returned orientation and rotation-lock state | `iphone_rotate` |
| Apps and links | List installed apps, launch or restart by bundle ID. Install a signed app, remove an app, stop it or open a URL through Xcode's devicectl | `iphone_list_apps`, `iphone_launch_app`, `app install/remove/stop/open` |
| Automation | Run a validated JSON flow, reuse one USB connection, and attach screen readback to supported actions | `flow`, `session`, `iphone_batch`, `mcp` |
| Screen recording | Save a short GIF from successive USB screenshots | `record` |
| Camera and microphone | Take photos, record audio or video, and stop a recording. Choose the iPhone camera in the USB companion or use the rear camera through macOS Continuity | `media status/photo/audio/video/stop` |
| Discover tools | List tools and inspect command help and JSON schemas | `tools`, `describe`, `--help` |

## Real-device demo

<p align="center">
  <img src="docs/studio-device.gif" alt="Studio records, checks, and replays an Accessibility flow on a USB-connected iPhone" width="1080"><br>
  <sub>Recorded on a physical iPhone SE over USB. Personal details are masked.</sub>
</p>

## Start

Download the [macOS preview](https://github.com/benny1020/iphone-harness/releases), extract the binary, and run `./iphone-harness studio --demo`.

<details>
<summary>Build from source</summary>

Build on macOS with Rust 1.89+ and the Xcode Command Line Tools.

```bash
git clone https://github.com/benny1020/iphone-harness.git
cd iphone-harness
cargo build --release --locked --manifest-path backend/Cargo.toml
export PATH="$PWD/backend/target/release:$PATH"

iphone-harness studio --demo
```

</details>

Open the localhost link printed by Studio. Demo mode runs without a phone. For a real iPhone, connect over USB, approve computer trust, enable Developer Mode for CoreDevice, then run `iphone-harness studio`. Use `iphone-harness status --json` to check the connection.

## Record and replay a check

1. Start Studio and select **Record flow**. Tap the iPhone screen or use **Tap label**.
2. Enter the text the screen should show and select **Expect**. Studio records a check after it sees that text.
3. Stop recording and select **Run flow** or **Download JSON**. A failed check stops the remaining steps and leaves the current screen visible in Studio.

The GIF starts in Accessibility, checks for VoiceOver, opens Display & Text Size and verifies Bold Text. It shows the first check stopping on the wrong screen, then a successful replay. [Recorded flow](examples/settings-accessibility.ko.json)

Use **Download JSON** to save the recorded labels, coordinates and typed text locally. Review the file before sharing it.

Touch coordinates are normalized to the portrait screen. PNG crop coordinates are pixels, measured from the top-left of the original screenshot. OCR and Continuity require macOS. Touch, rotation and other CoreDevice actions depend on the services exposed by the phone. The `app` commands require a full Xcode installation that provides devicectl. [Apple device tooling](https://developer.apple.com/documentation/xcode/interacting-with-devices-using-the-command-line)

Studio binds to IPv4 loopback and uses the session link printed on launch. The preview pauses when its tab is hidden. A screen frame unchanged from the previous one is omitted from the response body. The browser, CLI and MCP use the same device lease. [Security details](SECURITY.md)

## Control recipes

### Find a control on the screen

```bash
iphone-harness observe --limit 12
iphone-harness call iphone_scroll_to_text \
  --args '{"text":"General","direction":"down","max_swipes":4}'
iphone-harness call iphone_tap_text --args '{"text":"General","then":"elements"}'
```

Use the exact text in the phone's display language. Scroll stops when it finds the label, the screen stops changing or the swipe limit is reached. Pass `"tap":true` to tap a unique match in the same request.

### Capture and replay

```bash
iphone-harness call iphone_screenshot --output screen.png
iphone-harness record --seconds 6 --fps 3 --output screen-demo.gif
iphone-harness flow examples/open-settings.json --dry-run
iphone-harness flow examples/open-settings.json --inspect --json
```

GIF recording holds the USB lease for the capture. Use the physical phone during the capture. The frame rate depends on the device's snapshot latency. Plans validate every step before sending input and stop on failure. A session pins its original USB attachment.

### Manage signed apps

```bash
iphone-harness app install ./Sample.app
iphone-harness app open https://example.com
iphone-harness app stop com.example.Sample
iphone-harness app remove com.example.Sample --confirm
```

Removing an app also removes its local data. The `app` commands use the selected trusted USB device and delegate signing and installation checks to Xcode.

### Use the camera and microphone

```bash
iphone-harness media status --via continuity
iphone-harness media photo --camera back --output photo.jpg
iphone-harness media audio --seconds 10 --output clip.m4a
iphone-harness media video --camera front --microphone --seconds 10 --output clip.mov
iphone-harness media stop
```

USB capture uses a development-signed iOS companion, foreground permission and an eight-digit code entered locally. For macOS 14+ Continuity, pass `--via continuity` to capture and stop commands. [Media setup](companion/README.md)

## Connect an agent

Point your local MCP client at the Rust binary.

```json
{
  "mcpServers": {
    "iphone-harness": {
      "command": "/absolute/path/to/iphone-harness/backend/target/release/iphone-harness",
      "args": ["mcp"]
    }
  }
}
```

Use `IPHONE_HARNESS_DEVICE` to select an exact USB identifier when multiple devices are attached, `IPHONE_HARNESS_MODEL` for an optional model check, and `IPHONE_HARNESS_LOCK` to share the lease with another local client. Keep device identifiers and personal captures out of published examples.

## Implementation and verification

The Rust binary owns the device connection, tools, Studio server and capture handling. It uses [idevice](https://idevice.wiki/docs/service-reference/connection/coredevice-proxy/) for paired CoreDevice transport. Apple Vision and AVFoundation integrations use Objective-C and Swift. The browser uses bundled HTML, CSS and JavaScript.

[GitHub Actions](https://github.com/benny1020/iphone-harness/actions) builds the Rust binaries and the unsigned iOS companion. The README GIF shows USB screenshots, OCR-based taps, a successful replay and a failed starting-screen check on an iPhone SE (3rd generation). Rotation, media capture and app management have separate device and permission requirements.

```bash
cargo test --locked --manifest-path backend/Cargo.toml
python3 scripts/benchmark_session.py --requests 12 --rounds 3
```
