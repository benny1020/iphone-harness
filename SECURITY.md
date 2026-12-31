# Security

Use iPhone Harness with iPhones and accounts you are authorized to operate. The Rust backend talks to Apple's local USB multiplexer and uses pairing already approved on the device. The OS owns device trust and Developer Mode. The backend keeps pairing material in memory for the active connection.

## Device scope

The Rust backend pins the USB attachment and verifies the selected device before operating it. With no exact selector, exactly one USB device must be connected. A persistent session aborts if that attachment changes. The CLI lease coordinates local clients that use the same path.

## Data and action verification

The CLI uses standard input and output for MCP. Screen captures and locally recognized text can contain personal information. Keep them out of public issues, command transcripts and commits. Complete device and account authentication yourself.

A response can confirm that a launch request was delivered while a system overlay is still on screen. Inspect the result before continuing. Requests with uncertain delivery require rechecking the phone before another attempt.

## Repository audit

```bash
git config --local core.hooksPath .githooks
python3 security/audit_public.py --history
```

The publication audit checks tracked files and reachable commits for common private material. Known source snapshots from earlier commits are checked against their recorded upstream manifest.
