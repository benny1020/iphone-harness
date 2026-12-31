---
name: iphone-harness
description: Inspect a trusted USB-connected iPhone, list its installed apps, launch an app and verify its visible screen with the local iPhone Harness backend.
---

# iPhone Harness

1. Check `iphone-harness status --json`. When more than one USB device is attached, select the intended exact ID.
2. Start with `iphone-harness observe --limit 20` for visible text. Take a PNG only when needed. Keep captures and account details out of logs.
3. Use `iphone-harness tools` and `describe <tool>` to check enabled tools. Launch apps by exact bundle ID. Check the screen after a launch.
4. Use `call` for one request, `session` for connected requests, and `flow <file.json>` for guarded launches and text-based checks. A dry run checks the plan shape without connecting to a phone.
5. If an action timed out, inspect before deciding to retry. Treat system permission prompts and authentication as user actions.

For a requested photo, microphone recording or video, use `iphone-harness media` after the user has enabled the Media companion on the phone. The app displays the session code for local terminal entry. Keep the code and captured files out of the conversation and logs.

See the [public README](../../README.md).
