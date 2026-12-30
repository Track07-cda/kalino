# kalino-agent for Windows

The part of Kalino that sees a Windows screen and works its mouse and keys, with Kalino's window and an icon in the
tray. The installer puts it beside `kalino`, which starts it.

## Build

On Linux, with Rust, [Zig](https://ziglang.org/) and [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild):

```bash
rustup target add x86_64-pc-windows-gnu
cd crates
cargo zigbuild -p kalino-agent-win --profile agent --target x86_64-pc-windows-gnu
cargo zigbuild -p kalino-window --profile window --target x86_64-pc-windows-gnu
```

The agent is `crates/target/x86_64-pc-windows-gnu/agent/kalino-agent.exe` and its window's library
`crates/target/x86_64-pc-windows-gnu/window/kalino_window.dll`. Put the library beside the agent, with
`WebView2Loader.dll` (the one in the webview2-com-sys crate's `x64` folder, which the library loads) and the page
`client/ui` builds in a folder named `ui` (or name its folder in `KALINO_UI`).

## Window

Where Windows has the Microsoft Edge WebView2 Runtime (Windows 11 has it, and most of Windows 10), the agent shows
Kalino's window: the page `client/ui` builds, in a web view the library `client/tauri` makes, loaded from beside the
agent. There the user talks or types to Kalino, picks a model and changes the settings; the tray icon's menu opens the
settings and shows or hides the window. The window is left out of every screenshot, the agent's and any other
program's (`KALINO_WINDOW_IN_PICTURES=1` in the agent's environment keeps it in them), and the agent's clicks go
through it while it acts. Without the library or the runtime the agent works without its window, says why in its log,
and the tray's menu has no window items.

`kalino-agent.exe --app` is Kalino as the user opens it from the Start menu (the installer puts it there, with
`kalino-mark.ico`, the window's icon as `crates/agent` makes it): the island shows at once, the window when it is asked
for, and the agent runs `kalino` itself (the one beside it, or the one `KALINO_CORE` names). Opened again, it brings the window of the one that runs to
the front. `kalino stop`, and the installer before it replaces a version that runs, ask the agent to quit as its menu
does, which takes its icon out of the tray. `kalino-agent.exe --window` says nothing where the window can be had, else
how to have it.

## Shortcut

Right Ctrl tapped alone stops listening, and tapped again listens again; tapped twice quickly, Kalino listens all the
time. Another key is picked in the window's settings (Shortcut, Change) or the tray's menu (Change shortcut…). Esc
stops what Kalino is doing. The agent sees the keys through a low-level keyboard hook; `kalino-agent.exe --no-keys`
leaves the hook out, for an antivirus that objects to it, and then a click on the tray icon does what a tap does.

## Run by itself

`kalino-agent.exe` serves `127.0.0.1:28765` with a token in `%LOCALAPPDATA%\Kalino\agent.token` (or in the folder
`KALINO_HOME` names), for a core started elsewhere with `kalino live --computer http://127.0.0.1:28765`.
