# Kalino's messages between its core and its windows

The core runs a session. A window shows it and takes what the user does there: the Mac app's menu bar and conversation,
the tray and window on Windows and Linux. They talk in JSON, and every message is defined once, in
[schema.json](schema.json). [samples/](samples) has one or more files for each message.

## Where messages go

- **The core to a window (`show`).** The core posts each message to the desktop's agent (`POST /show` on its loopback
  HTTP server, one a call). The agent draws what is its own (the overlay, the caption, the menu) and hands the rest to
  its window as it is.
- **A window to the core (`event`).** What the user does goes into the agent's inbox, which numbers each event (`seq`,
  from 1). The core reads them with `GET /inbox?after=N`, a long poll that answers `inbox`.
- **A window to the app that holds it (`hostEvent`).** Stopping what is under way, quitting, hiding the window and
  docking or enlarging it are done by that app itself, the Mac app or the Tauri shell: a stop is the Esc the core
  already hears, and the core ends with the app.
- **The app to its window (`hostMessage`).** The app holds the window and tells it things of its own, such as which view
  to show when its menu's Settings… is picked.
- **What a window knows of its host.** The app gives its window one object, `window.kalino`: `send(event)` (an event or
  a host event), `on(handler)` (the core's messages and the app's own, in order), and the user's language and lines.
  The window knows nothing else of where it runs. Every app makes that object with the same script,
  [host.js](host.js): it runs the file in the page before the page's own scripts, called with the language and the
  lines, and hands the page messages through the function the file names.

## Messages

From the core:

| Message | What it is |
|---|---|
| `state` | How the run stands, in the user's language, with the step's label and where it acts |
| `chat` | A line of the conversation: the user's words, what the assistant did or said, or a note |
| `caption` | The words heard so far |
| `providers` | The model in use, the models to pick from, each provider's fields, the ways the user is heard (`speech`), and Kalino's update |
| `download` | A voice model downloading: bytes done of the total, running, done or failed |
| `config` | Kalino's settings as the core keeps them in settings.json, each as it is now |

From a window:

| Event | What it asks |
|---|---|
| `use`, `set`, `login`, `signin` | Pick a model or a way of hearing, set a provider up, sign in, the browser's answer |
| `logout` | Sign out of the ChatGPT plan; the keys of the others stay |
| `update` | Put the newest version in place, as `kalino update` does |
| `say` | Words the user typed to Kalino |
| `new` | Begin a new conversation |
| `retry` | Download the voice models again, after a download failed |
| `configure` | Set one of Kalino's settings, or put it back to its default |

To the app that holds the window:

| Host event | What it asks |
|---|---|
| `stop` | Stop what is under way, as Esc does |
| `quit` | Quit Kalino |
| `hide` | Hide the window; the menu bar or the tray shows it again |
| `minimize` | Minimize the window to the Dock or the taskbar |
| `layout` | Show the window docked at the side of the screen, large, or hidden behind the island |
| `permissions` | Open the page of System Settings where a permission is given |
| `listen` | Hear the user now, or nothing at all (off stops every hearing, all the time included) |
| `drag` | Move the window with the pointer, from a press on its head |
| `folder` | Choose a setting's folder in the system's folder chooser; the folder chosen goes to the core as that setting |
| `shortcut` | Take the next key pressed as the shortcut that starts and stops listening; it goes to the core as that setting |
| `key` | A key pressed or let go in the window, for an app that does not see keys in its own window (Windows) |
| `unfold` | From the island: show the window again |
| `fit` | From the island: its size, for its window |

From the app to its window:

| Message | What it says |
|---|---|
| `host` | Show a view (the conversation or the settings); the window's layout; the permissions still missing; whether the user is heard, all the time, and by which keys, and how loud; whether the pointer is on the island, and whether there is one; whether the core runs, with its last lines |

A secret never comes back from the core: a field that holds one says only whether it is set.
