# Security

Use iPhone Harness with iPhones and accounts you are authorized to operate. The Rust backend talks to Apple's local USB multiplexer and uses pairing already approved on the device. The OS owns device trust and Developer Mode. The backend keeps pairing material in memory for the active connection.

## Device scope

The Rust backend pins the USB attachment and verifies the selected device before operating it. With no exact selector, exactly one USB device must be connected. A persistent session aborts if that attachment changes. The Rust CLI and its MCP server share a lease with local clients configured to use the same path.

## Data and action verification

The CLI uses standard input and output for MCP. Screen captures and locally recognized text can contain personal information. Keep them out of public issues, command transcripts and commits. Complete device and account authentication yourself.

A response can confirm that a launch request was delivered while a system overlay is still on screen. Inspect the result before continuing. Requests with uncertain delivery require rechecking the phone before another attempt.

Touch and keyboard input require the paired CoreDevice display and input services. The Rust runner receives display-session packets over USB during input and discards them in memory. A batch reuses the display session and closes it after its last step. OCR taps use the center of an exact text match on the portrait display. Verify any action that sends, pays, deletes or alters an account before invoking it.

## Studio

Studio listens on IPv4 loopback. The terminal prints a session link with a random token in the URL fragment. The browser uses the token for device requests and removes it from the address bar after loading. The server checks the local Host and Origin, limits request bodies, and returns screen data with a no-store policy. Review screenshots, GIFs and recorded flows before sharing them. The README device demo masks account, network and battery usage details.

Browser actions use the CLI's shared device lease. Studio exposes a small set of screen, input and launch operations. Signed installation and removal use the explicit `app` CLI commands with Apple's devicectl.

## Camera and microphone

The optional Media companion listens on the iPhone loopback interface. The host uses the trusted USB connection to reach it. The user grants iOS camera or microphone permission, starts a foreground USB session and enters its temporary code locally. The code goes to the backend over stdin. Keep it out of chats, command arguments and logs.

The app shows the capture in progress. Disabling USB control, leaving the foreground or losing the capture connection ends the session or active capture. Files are transferred directly to the host and saved privately using a new output path. The phone removes its temporary recording after transfer or cancellation.

The optional macOS Continuity path uses system camera and microphone permissions. It selects an iPhone source, holds the shared lease during capture, and exposes its stop socket only inside that lease directory. Both media paths create private output files and refuse to overwrite a file.

## Repository audit

```bash
git config --local core.hooksPath .githooks
python3 security/audit_public.py --history
```

The publication audit checks tracked files and reachable commits for common private material. Known source snapshots from earlier commits are checked against their recorded upstream manifest.
