<h1 align="center">iPhone Harness</h1>

<p align="center"><strong>Observe, operate and verify on a real iPhone.</strong></p>

<p align="center">
  <b>English</b> · <a href="README.ko.md">한국어</a><br />
  <a href="#quick-start">Quick start</a> · <a href="#control-loop">Control loop</a> · <a href="#repeatable-flows">Flows</a> · <a href="#command-reference">Commands</a>
</p>

iPhone Harness is a local CLI for agents and scripts. It combines compact accessibility reads, live tool discovery and guarded actions over an existing iPhone connection. Use a persistent session to work through an unfamiliar screen, or run a JSON flow for a known sequence.

## Quick start

Use Python 3.9 or later on macOS or Linux and a real iPhone paired with a running [iphone-control daemon](https://github.com/Derrors/iphone-control#quick-start). The quick start below assumes the upstream binary is in `~/.local/bin`. Set `IPHONE_HARNESS_BACKEND` if you installed it elsewhere.

```bash
git clone https://github.com/benny1020/iphone-harness.git
cd iphone-harness
export PATH="$PWD/bin:$PATH"

iphone-harness status --json
iphone-harness tools
iphone-harness observe --limit 20
```

Any single selected iPhone can be used by default. If more than one device is attached, set `IPHONE_HARNESS_DEVICE` to the exact identifier of the device selected in the backend. Use `iphone-harness doctor` for pairing and connection diagnostics.

## Control loop

```mermaid
flowchart LR
    A[Agent or script] --> B[CLI / JSON Lines session]
    B --> C[Device check and shared lease]
    C --> D[iphone-control daemon]
    D --> E[Paired iPhone]
    E -->|Elements or screenshot| A
```

**Observe.** Start with a small accessibility read. Use a filter when you know the element type or label. Use a screenshot for graphics and overlays.

```bash
iphone-harness observe --filter Button --limit 12 --json
iphone-harness call iphone_screenshot --output /tmp/iphone-screen.jpg
```

**Act.** Query the live schema before sending arguments. Use element identifiers and exact labels when available. For example, open the built-in Settings screen and ask for one settled UI read.

```bash
iphone-harness describe iphone_launch_app
iphone-harness call iphone_launch_app \
  --args '{"app":"com.apple.Preferences","then":"elements"}'
```

**Verify.** Check the returned screen or wait for a specific element. Inspect the phone before retrying an action with uncertain delivery. See [device and data safety](SECURITY.md) for the operational boundaries.

## Repeatable flows

Put steps in a JSON file and execute them as one backend batch. The harness enables the foreground-app guard and can return the final accessibility elements on request. The backend checks step inputs before executing the batch.

```bash
iphone-harness flow examples/open-settings.json --dry-run
iphone-harness flow examples/open-settings.json --inspect --json
```

[The sample](examples/open-settings.json) uses the Settings bundle identifier. Add exact element matches for the device's current language when your flow needs them. A dry run prints the payload without connecting or sending actions.

For a task that needs decisions between actions, use one JSON Lines session. Responses include request IDs, elapsed time and the full MCP result. The session holds its device lease from the first guarded request, stops when the selected device changes and ends on a tool error or uncertain delivery.

```bash
iphone-harness session <<'JSONL'
{"id":"state","tool":"iphone_status"}
{"id":"buttons","tool":"iphone_list_elements","arguments":{"filter":"Button","limit":12}}
JSONL
```

## Command reference

| Command | Use |
| --- | --- |
| `status --json` / `doctor` | Check target selection and the lease, or run backend diagnostics. |
| `tools` / `describe <tool>` | Discover tools and input schemas from the installed backend. |
| `observe --filter <text> --limit <n>` | Read a bounded set of accessibility elements. |
| `call <tool> --args <json>` | Send one tool request. Use `--args -` to read JSON from stdin. |
| `session` | Use one MCP connection for multiple JSON Lines requests. |
| `flow <file> --inspect` | Run a user-supplied JSON batch and read the final screen. |
| `lock <name>` / `unlock <name>` | Hold a shared lease while using a cooperating direct MCP client. |

<details>
<summary>Configuration</summary>

| Environment variable | Purpose |
| --- | --- |
| `IPHONE_HARNESS_DEVICE` | Optional exact identifier of the backend's selected device. |
| `IPHONE_HARNESS_MODEL` | Optional constraint on the expected hardware model identifier. |
| `IPHONE_HARNESS_BACKEND` | Backend executable. Defaults to `~/.local/bin/iphone-control`. |
| `IPHONE_HARNESS_SOCKET` | Local daemon socket. Defaults to `~/.local/share/iphone-control/ctl.sock`. |
| `IPHONE_HARNESS_LOCK` | Lease directory shared by cooperating clients. Defaults to the socket path plus `.harness-lock`. |

</details>

## Use with agents

Install the CLI and [agent skill](skills/iphone-harness/SKILL.md) from the root of the clone. Include `~/.local/bin` in your PATH.

```bash
mkdir -p ~/.local/bin ~/.codex/skills ~/.claude/skills
ln -s "$PWD/bin/iphone-harness" ~/.local/bin/iphone-harness
ln -s "$PWD/skills/iphone-harness" ~/.codex/skills/iphone-harness
ln -s "$PWD/skills/iphone-harness" ~/.claude/skills/iphone-harness
```

## Build and measure

The Rust phone backend is included at [upstream/iphone-control](upstream/iphone-control) with its original [MIT license](upstream/iphone-control/LICENSE). It is a verbatim copy of [Derrors/iphone-control v0.6.1](https://github.com/Derrors/iphone-control/tree/v0.6.1). The Python CLI speaks the backend's MCP protocol and needs no third-party Python packages.

```bash
cargo build --release --locked --manifest-path upstream/iphone-control/Cargo.toml -p iphone-control
export IPHONE_HARNESS_BACKEND="$PWD/upstream/iphone-control/target/release/iphone-control"
"$IPHONE_HARNESS_BACKEND" --version
python3 -m unittest discover -s tests
python3 scripts/benchmark_session.py --requests 12 --rounds 3
```

On one connected iPhone in three rounds of 12 status requests, the median was **534 ms** for separate calls and **118 ms** for one persistent session. This measures status and connection overhead. The optional [SE3 compatibility patch](patches/iphone-control-v0.6.1-se3.patch) can be applied locally to the bundled source before building.
