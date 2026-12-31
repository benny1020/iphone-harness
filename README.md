<h1 align="center">iPhone Harness</h1>

<p align="center"><strong>A local USB control harness for a real iPhone.</strong></p>

<p align="center">
  <b>English</b> · <a href="README.ko.md">한국어</a><br />
  <a href="#start">Start</a> · <a href="#control-loop">Control loop</a> · <a href="#repeatable-flows">Flows</a> · <a href="#implementation">Implementation</a>
</p>

iPhone Harness is a Rust CLI and local MCP server for a trusted USB iPhone. It can inspect the screen, launch apps, send touch and keyboard input, and execute a validated batch in one connected session.

## Start

On a Mac, install Rust 1.89+ and the Xcode Command Line Tools. Connect the iPhone over USB, approve computer trust and enable Developer Mode for CoreDevice services. USB status and screenshot support have been checked on an iPhone SE with iOS 27.3.1.

```bash
git clone https://github.com/benny1020/iphone-harness.git
cd iphone-harness
cargo build --release --locked --manifest-path backend/Cargo.toml
export PATH="$PWD/backend/target/release:$PATH"

iphone-harness status --json
iphone-harness tools
iphone-harness observe --limit 20
```

Unlock the iPhone and leave the display on for screen inspection. When several phones are attached, list them with `iphone-harness call iphone_list_devices`, then set `IPHONE_HARNESS_DEVICE` to the intended USB device ID.

## Control loop

```mermaid
flowchart LR
    A[Agent or script] --> B[CLI / MCP stdio]
    B --> C[First-party Rust backend]
    C --> D[Paired USB iPhone]
    D -->|Screenshot| C
    C -->|Visible text and results| A
```

**Observe.** `observe` reads visible text using on-device screenshots and Apple Vision OCR on the Mac. The JSON result includes normalized screen bounding boxes and OCR confidence. Use a PNG when you need visual context.

```bash
iphone-harness observe --limit 12 --json
iphone-harness call iphone_screenshot --output /tmp/iphone-screen.png
```

**Launch and verify.** Query the live tool schema. A launch response confirms the device accepted the request. Check the screen for the expected app before moving on.

```bash
iphone-harness describe iphone_launch_app
iphone-harness call iphone_launch_app \
  --args '{"app":"com.apple.Preferences","then":"elements"}'
```

**Send input.** First check the services advertised by the selected phone. Touch uses normalized portrait coordinates, with `(0, 0)` at the top left. An OCR tap requires a unique text match unless you supply a match index.

```bash
iphone-harness call iphone_capabilities --json
iphone-harness describe iphone_gesture
iphone-harness call iphone_tap_text --args '{"text":"General","then":"elements"}'
```

| Control | Available commands |
| --- | --- |
| Device and apps | Status, device selection by exact USB ID, app inventory, launch and restart |
| Screen | PNG screenshot, OCR text, exact text appearance or disappearance |
| Touch | Tap, repeat tap, text tap, hold, swipe, drag and up to five contacts |
| Keyboard and buttons | Printable US-layout text, named keys, Home, lock, volume and media keys |
| Camera and microphone | Photo, audio, video and stop via the USB companion or macOS Continuity |

The input tools require the device to advertise the remote display and HID services. Tool responses identify delivery, and optional screen readback helps verify the effect. The gesture, key and button code is build-tested. Physical input verification is pending.

**Connect an agent.** Configure a local MCP client with the absolute path to the Rust binary and the argument `mcp`. The MCP server and the CLI use the same lease path.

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

## Camera and microphone

Install the [Media companion](companion/README.md) on the iPhone with Xcode. Open it, grant the required iOS permissions, and enable USB control. Enter its session code in the local terminal when prompted.

```bash
iphone-harness media status
iphone-harness media photo --camera back --output photo.jpg
iphone-harness media audio --seconds 10 --output recording.m4a
iphone-harness media video --camera front --microphone --seconds 10 --output clip.mov
```

Run `iphone-harness media stop` in another terminal to finish a recording early. The original command saves the resulting file. Video records silently by default. The companion shows when it is capturing and stops capture when USB control is disabled or the app leaves the foreground.

On macOS 14+, the `--via continuity` option uses Apple's Continuity Camera. Check availability with `iphone-harness media status --via continuity`. This option supports the rear camera and microphone when macOS exposes them. The front camera uses the iOS companion. Use the same `--via continuity` flag on `stop` when stopping a Continuity recording. [Media setup](companion/README.md)

## Repeatable flows

Run a JSON plan in one connection. Plans can launch or restart apps, send input, wait and check exact visible text. The backend validates the steps before execution and stops on failure. Match text to the language on the iPhone.

```bash
iphone-harness flow examples/open-settings.json --dry-run
iphone-harness flow examples/open-settings.json --inspect --json
```

Use a JSON Lines session when the next request depends on the previous result. A session pins the USB attachment and stops if the device is replaced or reconnected.

```bash
iphone-harness session <<'JSONL'
{"id":"state","tool":"iphone_status"}
{"id":"screen","tool":"iphone_list_elements","arguments":{"limit":12}}
JSONL
```

| Command | Use |
| --- | --- |
| `status --json` / `doctor` | Check the selected device and shared lease. |
| `tools` / `describe <tool>` | Inspect the backend's advertised capabilities and JSON schema. |
| `observe --filter <text> --limit <n>` | Read a bounded set of visible text. |
| `media <operation>` | Inspect permissions, capture or stop recording through the iOS companion. |
| `call <tool> --args <json>` | Send one request. Use `--args -` to read arguments from stdin. |
| `session` / `flow <file>` | Reuse a connection or execute a prevalidated plan. |
| `mcp` | Serve the local tool schemas and execute requests under the shared lease. |

<details>
<summary>Configuration</summary>

| Variable | Purpose |
| --- | --- |
| `IPHONE_HARNESS_DEVICE` | Exact ID of the intended USB device. |
| `IPHONE_HARNESS_MODEL` | Optional hardware-model check. |
| `IPHONE_HARNESS_LOCK` | Shared CLI lease directory. |

</details>

## Implementation

[The Rust backend](backend) owns device selection, USB session management, tool validation and MCP. It uses the [idevice crate](https://github.com/jkcoxson/idevice) for paired Apple service transport and [Apple Vision](https://developer.apple.com/documentation/vision/vnrecognizetextrequest) for local OCR. The [agent skill](skills/iphone-harness/SKILL.md) describes the control and verification loop. See [SECURITY.md](SECURITY.md) for the trust boundary.

```bash
cargo test --locked --manifest-path backend/Cargo.toml
python3 -m unittest discover -s tests
python3 scripts/benchmark_session.py --requests 12 --rounds 3
```

The benchmark measures status-call overhead. A persistent session uses one Rust process and one device selection across the requests. Screen captures, OCR, and physical input latency are separate measurements. The Swift companion and Continuity helper use Apple's AVFoundation APIs.
