//! The agent's window on Windows, from its library beside the program (client/tauri, window::LIBRARY, with WebView2's
//! loader beside it), made where the system has the WebView2 Runtime: it runs on a thread of its own, in this process
//! (window::Shell), and the tray stays the agent's own (ui). The window's side (crate::app) is there either way: the
//! core's messages, the tray's menu and the core the app runs go through it; without the window the agent says once
//! how to have it, and the tray's menu has none of the window's items. As the app the user opened (--app) the window
//! shows at once and the core runs as the agent's child; a second start of the app has the agent that runs bring its
//! window to the front (asked_another).

use super::own;
use super::ui;
use crate::agent::Agent;
use crate::app::App;
use crate::launch::Started;
use crate::window::{self, Do, Happened, Layout, Run, Shell};
use crate::wire::Json;
use crate::{bridge, child, lang, signal};
use serde_json::Value;
use std::ffi::CString;
use std::path::Path;
use std::sync::Arc;
use windows::core::{HSTRING, PCSTR};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
                                  CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
                                            LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::Registry::{RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName,
                                FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH};
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONWARNING, MB_OK};

/// The window's library, loaded from beside the program at `program`; why not where it could not be: not there, or
/// a library it loads (WebView2's loader) missing. Its own folder and the system's are where what it loads is looked
/// for, and nowhere else.
pub fn load(program: &Path) -> Result<&'static Shell, String> {
    if let Some(s) = Shell::loaded() {
        return Ok(s);
    }
    let file = program.parent().unwrap_or(Path::new("")).join(window::LIBRARY);
    if !file.is_file() {
        return Err(format!("{} is not there", file.display()));
    }
    let handle = unsafe {
        LoadLibraryExW(&HSTRING::from(file.as_path()), None, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32)
    }.map_err(|e| format!("{}: {}", file.display(), e.message()))?;
    let call = |name: &str| {
        let named = CString::new(name).unwrap_or_default();
        unsafe { GetProcAddress(handle, PCSTR(named.as_ptr().cast())) }
            .ok_or_else(|| format!("{} has no {name}", file.display()))
    };
    let (run, act) = (call(window::RUN)?, call(window::DO)?);
    // the same calls by the types window.rs gives them: on Windows x64 the system's way of calling is C's
    Ok(Shell::found(unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, Run>(run) },
                    unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, Do>(act) }))
}

/// The line that says how to have the window where the WebView2 Runtime is not there, or the window could not be
/// made (what the runtime would do).
pub fn missing() -> String {
    #[rustfmt::skip]
    let line = lang::tr("Kalino's window needs the Microsoft Edge WebView2 Runtime. It is at https://developer.microsoft.com/microsoft-edge/webview2/consumer/; install it, then start Kalino again. Until then, Kalino runs without its window.", &[]);
    line
}

/// Where Microsoft keeps the version of the WebView2 Runtime installed (its pv), for the whole machine (as a 32-bit
/// program sees it on a 64-bit Windows) and for the user alone.
const RUNTIME: [(HKEY, &str); 2] = [
    (HKEY_LOCAL_MACHINE, "SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"),
    (HKEY_CURRENT_USER, "Software\\Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"),
];

/// The WebView2 Runtime's version, where one is installed (a version that is not 0.0.0.0, as Microsoft says to read
/// it); None where none is.
pub fn runtime() -> Option<String> {
    RUNTIME.iter().find_map(|&(root, key)| {
        let mut text = [0u16; 64];
        let mut size = std::mem::size_of_val(&text) as u32;
        let read = unsafe {
            RegGetValueW(root, &HSTRING::from(key), &HSTRING::from("pv"), RRF_RT_REG_SZ, None,
                         Some(text.as_mut_ptr().cast()), Some(&mut size))
        };
        let version = String::from_utf16_lossy(&text[..(size as usize / 2).saturating_sub(1).min(text.len())]);
        (read.is_ok() && !version.is_empty() && version != "0.0.0.0").then_some(version)
    })
}

/// kalino-agent.exe --window: nothing where Kalino's window can be had here, else the line that says how to have it
/// (missing), and 1 (the installer says it).
pub fn check() -> i32 {
    if runtime().is_some() {
        return 0;
    }
    println!("{}", missing());
    1
}

/// The window's side for `agent`, with its window where the system has what that needs: its page from its folder (the
/// one KALINO_UI names, else ui beside the program), the tray's menu given to the tray. As the app the user opened
/// (`started`.app) the window shows at once, and the core runs as the agent's child on this agent's `port`.
pub fn open(agent: &Arc<Agent>, started: &Started, port: u16) {
    let program = crate::folder::program();
    let here = std::env::current_dir().unwrap_or_default();
    let folder = bridge::folder(std::env::var(bridge::UI_VARIABLE).ok().as_deref(), &program, &here);
    let shell = match runtime() {
        Some(_) => load(&program).and_then(|s| bridge::page_there(&folder).map(|_| s)),
        None => Err(missing()),
    };
    let to_shell = shell.as_ref().ok().copied();
    let app = App::new(agent.clone(), move |command: &Json| {
        if let Some(items) = command.get("menu").and_then(Value::as_array) {
            ui::menu_now(items.clone());                    // the tray is the agent's own
        } else if let Some(asked) = command.get("folder") {
            let text = |k: &str| asked.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            choose_folder(text("name"), text("at"));
        } else if let Some(s) = to_shell {
            s.act(command);
        }
    }, "", || {
        ui::quit();
    });
    ui::hold(app.clone());
    app.menu();
    match shell {
        Ok(s) => {
            ui::windowed(true);
            let script = bridge::host(lang::code(), &lang::texts(lang::code()));
            // the island shows; the window waits until it is asked for
            let setup = window::setup(&folder.display().to_string(), &script, Layout::Panel, false,
                                      window::menu(&agent.menu_state(), false), &window::icon(), window::ICON);
            let (told, is_app, said) = (app.clone(), started.app, std::sync::Once::new());
            s.run(&setup, move |h| {
                if h == Happened::Loaded {
                    said.call_once(|| crate::place::log("the window's page has loaded"));
                }
                told.happened(h)
            }, move || {
                ui::windowed(false);
                without(is_app, &missing());                // made, it would have shown: WebView2 is what fails
            });
        }
        Err(why) => without(started.app, &why),
    }
    if started.app {
        let core = child::core(std::env::var(child::CORE_VARIABLE).ok().as_deref(), &program,
                               &crate::folder::user_home());
        app.run_core(&core, &format!("http://127.0.0.1:{port}"), &started.token_file.display().to_string());
    }
}

/// No window to be had: said once in the agent's log; the app the user opened has nothing to show then, and says so in
/// a box of the system's before it ends.
fn without(app: bool, why: &str) {
    crate::place::log(why);
    if app {
        unsafe { MessageBoxW(None, &HSTRING::from(why), &HSTRING::from("Kalino"), MB_OK | MB_ICONWARNING) };
        std::process::exit(2);
    }
}

/// The system's folder chooser over Kalino's window, for the folder setting `name`, opened at `at` ("" for where it
/// likes), on a thread of its own: the folder chosen goes to the window's side (Happened::Chosen), nothing when the
/// user cancels.
fn choose_folder(name: String, at: String) {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let chosen = (|| -> windows::core::Result<String> {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
            if !at.is_empty() {
                if let Ok(there) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(at.as_str()), None) {
                    let _ = dialog.SetFolder(&there);
                }
            }
            dialog.Show(own::window())?;
            let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let folder = path.to_string().unwrap_or_default();
            CoTaskMemFree(Some(path.0 as *const _));
            Ok(folder)
        })();
        CoUninitialize();
        if let (Ok(folder), Some(app)) = (chosen, ui::app()) {
            if !folder.is_empty() {
                app.happened(Happened::Chosen(name, folder));
            }
        }
    });
}

/// The agent that runs, where one does, asked to bring its window to the front (a second start of the app), and let
/// to: whether one was.
pub fn asked_another() -> bool {
    signal::ask(signal::OPEN, None).is_some()
}
