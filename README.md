<h1 align="center">iPhone Harness</h1>

<p align="center"><strong>A local iPhone connector for agents.</strong></p>

<p align="center">
  Run a prepared workflow, check the result, and hand sign-in back to the person holding the phone.
</p>

<p align="center">
  <b>English</b> · <a href="README.ko.md">한국어</a><br />
  <a href="#quick-start">Quick start</a> · <a href="#how-it-works">How it works</a> · <a href="#command-reference">Commands</a> · <a href="#sign-in-handoff">Sign-in</a>
</p>

## Quick start

Use a Mac with Python 3.9 or later and an iPhone paired with a running [iphone-control daemon](https://github.com/Derrors/iphone-control#quick-start). Follow the upstream setup to pair the phone and start the service.

```bash
git clone https://github.com/benny1020/iphone-harness.git
cd iphone-harness
./bin/iphone-harness status
./bin/iphone-harness flows
```

The default target is iPhone SE (3rd generation), model `iPhone14,6`. For another model, find its identifier with `iphone-control devices` and set `IPHONE_HARNESS_MODEL`. Run `./bin/iphone-harness doctor` to diagnose a connection issue.

Try the bundled CGV workflow. It opens the official cinema listings and waits for the `극장별 예매` heading, which confirms that the expected page loaded.

```bash
./bin/iphone-harness flow cgv-web-showtimes --json
```

## How it works

```mermaid
flowchart LR
    A[Codex / Claude Code] --> B[iPhone Harness CLI]
    C[App catalog and workflows] --> B
    B --> D[Device check and shared lease]
    D --> E[iphone-control MCP and daemon]
    E --> F[Paired iPhone]
```

The Python CLI discovers tools from the installed MCP backend and checks that the configured iPhone is the sole connected device selected for control before screen access or actions. A shared lease coordinates agents that use the same lock. The upstream Rust daemon handles screen reads, input and app launches. A verbatim copy of the daemon source lives in [upstream/iphone-control](upstream/iphone-control).

| Feature | How to use it |
| --- | --- |
| **Prepared workflows** | `flows` lists the shipped routes. `flow <name>` batches the steps and checks the expected result. Use `--inspect` when you need the final screen elements. |
| **Live tool discovery** | `tools` lists available actions. `describe <tool>` reads the schema from the running backend before you call it. |
| **Persistent sessions** | `session` sends JSON Lines requests through one MCP connection. It stops at the first error and releases any lease it acquired. |
| **App catalog** | `launch <alias>` opens an installed app by bundle ID. `store <alias>` opens its App Store page for installation. |
| **Sign-in handoff** | `vault begin <alias>` opens the app and pauses cooperative screen access while the user signs in. |

In three runs on a connected iPhone SE, 12 read-only status requests took a median of **554 ms** as separate CLI calls and **128 ms** through one persistent session. This measures status requests and connection setup. Screen and app timings depend on the task.

## App catalog

| Aliases | Example agent task |
| --- | --- |
| `cgv`, `megabox`, `lotte-cinema` | Compare screenings and prepare a booking. |
| `t-membership` | Check participating cinemas and member offers. |
| `coupang` | Compare products, prices and delivery options. |
| `naver`, `naver-map` | Look up places, opening hours or directions. |

These aliases are defined in [apps.json](apps.json). Prepared workflows are defined in [flows.json](flows.json). The bundled workflow is `cgv-web-showtimes`. Other app tasks use the phone's current screen.

## Command reference

These examples assume you have added `bin/` to your PATH for the current shell.

```bash
export PATH="$PWD/bin:$PATH"
iphone-harness tools
iphone-harness describe iphone_tap_element
iphone-harness call iphone_list_elements --args '{"limit":25}' --json
```

Choose `session` when several requests belong together. Each response includes the request ID, result and elapsed time.

```bash
iphone-harness session <<'JSONL'
{"id":"state","tool":"iphone_status"}
{"id":"screen","tool":"iphone_list_elements","arguments":{"limit":25}}
JSONL
```

| Command | Use |
| --- | --- |
| `status` / `doctor` | Check the device and lease, or run the backend diagnostics. |
| `tools --developer` | Include the backend's opt-in developer tools. |
| `apps --json` | Read the app catalog from a script. |
| `lock <name>` / `unlock <name>` | Hold the shared lease when using the backend through direct MCP. |
| `vault list` / `vault status` | View service aliases or check whether a sign-in handoff is active. |

<details>
<summary>Configuration</summary>

| Variable | Purpose |
| --- | --- |
| `IPHONE_HARNESS_MODEL` | Expected device model identifier. |
| `IPHONE_HARNESS_BACKEND` | Path to the upstream binary. Defaults to `~/.local/bin/iphone-control`. |
| `IPHONE_HARNESS_SOCKET` | Daemon socket. Defaults to `~/.local/share/iphone-control/ctl.sock`. |
| `IPHONE_HARNESS_LOCK` | Shared lease path. Point cooperating clients for the same device at the same path. |

</details>

## Sign-in handoff

The standalone Rust vault keeps account credentials in an encrypted local file. Build it on the Mac with Rust 1.89 or later and the Xcode Command Line Tools, then open it to set a master passphrase and add an entry.

```bash
cargo install --path vault --locked
iphone-harness-vault
```

1. The agent runs `iphone-harness vault begin naver`, using the service alias from the catalog.
2. You read the account details in the vault window and sign in on the iPhone.
3. Close the sign-in screen and complete Mac authentication with `iphone-harness vault finish` to resume control.

The lease is enforced by cooperating clients. Authorization, storage and trust boundaries are documented in [SECURITY.md](SECURITY.md).

## Use with Codex or Claude Code

Install the command and link the [agent skill](skills/iphone-harness/SKILL.md) from the root of the clone. Keep `~/.local/bin` on your PATH.

```bash
mkdir -p ~/.local/bin ~/.codex/skills ~/.claude/skills
ln -s "$PWD/bin/iphone-harness" ~/.local/bin/iphone-harness
ln -s "$PWD/skills/iphone-harness" ~/.codex/skills/iphone-harness
ln -s "$PWD/skills/iphone-harness" ~/.claude/skills/iphone-harness
```

Try asking your agent to compare movie showtimes and stop before booking. The skill describes when to use a prepared route, check the screen, hand over sign-in or ask for confirmation.

## Build the phone backend

A standard clone includes the complete [iphone-control v0.6.1](https://github.com/Derrors/iphone-control/tree/v0.6.1) source and its license notices. Build it from the root of the clone with Rust and the Xcode Command Line Tools.

```bash
cargo build --release --locked --manifest-path upstream/iphone-control/Cargo.toml -p iphone-control
export IPHONE_HARNESS_BACKEND="$PWD/upstream/iphone-control/target/release/iphone-control"
"$IPHONE_HARNESS_BACKEND" --version
```

Run the built binary through the [upstream setup](https://github.com/Derrors/iphone-control/tree/v0.6.1#quick-start) to configure its daemon. If it uses a custom socket, set `IPHONE_HARNESS_SOCKET` to match.

For the Korean Touch ID and SE3 Home-button fixes, apply the optional compatibility patch locally before building.

```bash
git apply --directory=upstream/iphone-control patches/iphone-control-v0.6.1-se3.patch
```

## Development

| Path | Contents |
| --- | --- |
| [bin/iphone-harness](bin/iphone-harness) | Python CLI, device checks, MCP sessions and leases. |
| [apps.json](apps.json) · [flows.json](flows.json) | App aliases and prepared routes. |
| [skills/iphone-harness](skills/iphone-harness) | Agent instructions for Codex and Claude Code. |
| [upstream/iphone-control](upstream/iphone-control) | Original v0.6.1 device-control source, imported in full. |
| [vault/](vault) · [security/](security) | Local Rust vault, sign-in confirmation and publication audit. |
| [patches/](patches) | Optional Korean Touch ID and SE3 Home-button patch for upstream v0.6.1. |

```bash
python3 -m unittest discover -s tests
cargo test --locked --manifest-path vault/Cargo.toml
git config --local core.hooksPath .githooks
python3 security/audit_public.py --history
```

The device-control backend comes from [Derrors/iphone-control](https://github.com/Derrors/iphone-control). The compatibility patch targets [v0.6.1](https://github.com/Derrors/iphone-control/tree/v0.6.1) and includes the [upstream MIT license](patches/LICENSE.iphone-control).
