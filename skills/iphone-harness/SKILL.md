---
name: iphone-harness
description: Inspect and control a trusted USB iPhone with the Rust CLI or the local iPhone Harness MCP server.
---

# iPhone Harness

1. Check `iphone-harness status --json`. When more than one USB device is attached, select the intended exact ID.
2. Start with `iphone-harness observe --limit 20` for visible text. Take a PNG only when needed. Keep captures and account details out of logs.
3. Use `iphone-harness tools` and `describe <tool>` to check schemas. Query `iphone_capabilities` for the connected services. Launch apps by exact bundle ID and verify the expected screen with `then` or a text condition.
4. Use `call` for one request, `session` for connected requests, and `flow <file.json>` to validate and batch known actions. Touch uses portrait coordinates from 0 to 1. Use a current screen and require a unique match for OCR taps. Use `mcp` when connecting a local agent client.
5. If an action timed out, inspect before deciding to retry. Treat system permission prompts and authentication as user actions.

Use `studio` for local browser control and `studio --demo` for a device-free sample. Use `iphone_scroll_to_text` to locate an exact visible label with a bounded number of swipes. Use `record` for an explicitly requested screen GIF. Review captured media before publishing it.

For a requested photo, microphone recording or video, use `iphone-harness media`. The USB companion displays the session code for local terminal entry. On a Mac, `media status --via continuity` checks the Apple-provided rear camera and microphone sources. Keep session codes and captured files out of the conversation and logs.

See the [public README](../../README.md).
