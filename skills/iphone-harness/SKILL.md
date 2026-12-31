---
name: iphone-harness
description: Inspect and operate an authorized iPhone using accessibility elements, device controls, screenshots, persistent MCP sessions and repeatable JSON flows.
---

# iPhone Harness

1. Check `iphone-harness status --json` for a selected device and a free lease. If several devices are attached, use an explicitly configured target.
2. Start with `iphone-harness observe --limit 25`. Use `--filter` to narrow the result. Use a screenshot for unlabeled controls or when an overlay could hide the target.
3. Use `iphone-harness tools` and `describe <tool>` for the installed backend's capabilities. Prefer element identity, an exact label and a containing row when selecting an actionable control.
4. Use `call` for one action, `session` for an interactive sequence and `flow <file.json>` for a deterministic plan. Use `flow --dry-run` to check the batch shape before running it. Ask for a final element read only when it is needed.
5. Check the result before assuming that a tap, text input or navigation succeeded. If delivery is uncertain, inspect the screen before deciding whether to send another action. Use the shared lease when making direct MCP calls.
6. Get approval before money moves, a message is sent, data is deleted or an account or permission changes. Leave authentication prompts for the device owner. Keep credentials and captures out of chat logs and source control.

See the [public command reference](../../README.md#command-reference).
