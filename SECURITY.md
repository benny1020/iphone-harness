# Security

iPhone Harness runs as the logged-in user and talks to a local iphone-control daemon. Use it with devices and accounts you are authorized to operate. The daemon owns device pairing, transport and power or unlock behavior.

## Device scope

The CLI checks the selected device before screen reads and actions. With no explicit target, exactly one device must be connected. Set `IPHONE_HARNESS_DEVICE` to an exact device identifier if several are connected. A persistent session stops before the next guarded operation if its selected device changes.

The shared lease coordinates clients configured with the same lock path. Clients using direct MCP need to acquire that lease explicitly. Restrict access to the daemon socket and to any remote viewer or MCP endpoint you enable.

## User approval and data

Use the agent skill's approval rules before purchases, messages, deletion and account or permission changes. Handle device and account authentication directly on the device. Keep captures, device identifiers and session materials out of public issues and commits.

A timed-out action may have reached the phone. Inspect the screen and check the tool's delivery status before deciding whether to try again. A JSON Lines session stops on a tool error, uncertain delivery or a reported readback failure.

## Repository audit

```bash
git config --local core.hooksPath .githooks
python3 security/audit_public.py --history
```

The hooks check files and commit history for common private material. They verify the bundled source against the exact upstream release manifest. Keep device-specific settings in the environment. The included v0.6.1 source has upstream dependency advisories, including the end of maintenance for `chrono`. [RustSec advisory](https://rustsec.org/advisories/RUSTSEC-2026-0543.html)
