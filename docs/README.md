# How Kalino is built

These pages are for people who read or change Kalino's code. How to install and use Kalino is on
[heykalino.com/docs](https://heykalino.com/docs).

## The parts

Kalino is a core and, on each computer, an agent with a window.

| Folder | What it is |
| --- | --- |
| [crates/](../crates) | The core, in Rust, the same on every platform |
| [client/mac](../client/mac) | The Mac agent, in Swift: the screen, the mouse and keys, the menu bar, the window |
| [client/win](../client/win) | The Windows agent, in Rust |
| [client/linux](../client/linux) | The Linux agent, in Rust |
| [client/tauri](../client/tauri) | The window on Linux and Windows: a web view, and the tray on Linux |
| [client/ui](../client/ui) | The window's page, in Svelte, shared by every platform |
| [protocol](../protocol) | The messages between the core, the agents and the window |
| [tests](../tests) | Tests of the window and of how an agent talks to it |

The core's crates, from the bottom up:

| Crate | What it does |
| --- | --- |
| wire | What the core and its agents both hold to: the routes, the actions, the pictures, Kalino's folder |
| voice | Speech recognition on the CPU, through ONNX Runtime |
| agent | The agent's side shared by Windows and Linux: a small HTTP server on the loopback address |
| base | Where things are kept, locks, secrets, the user's language |
| desktop | The core's side of a desktop: an agent over HTTP |
| models | How the core asks a model: the providers' formats and the spending ledger |
| judge | Checks on what is about to run: safety, where a named click lands |
| planner | What the model is told and asked, and what its replies come to |
| engine | The run: the state machine and the terminal |
| kalino | The `kalino` program: its commands, the model picked, the start |

Each crate uses only the crates above it in this list.

## How they talk

The agent serves a small HTTP API on the loopback address, with a token only the core can read. The core asks it for
screenshots and sends it actions. What the user does in the window goes to the agent, which keeps it for the core to
fetch. What the core shows goes the other way. [protocol/README.md](../protocol/README.md) lists every message, and
[protocol/schema.json](../protocol/schema.json) defines them; the window's types are made from the schema.

## Build and test

The core:

```bash
cd crates
cargo build --release -p kalino     # target/release/kalino
cargo test -p kalino-agent-core
```

The window's page:

```bash
cd client/ui
npm ci
npm test
npm run build                  # dist/
```

Each agent's own README says how to build it: [Mac](../client/mac/README.md), [Windows](../client/win/README.md),
[Linux](../client/linux/README.md).
