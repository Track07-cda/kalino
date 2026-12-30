//! Keys as X names them (keysyms): a key the host names, and a modifier, as both desktops press them (X11's XTEST by
//! the keyboard map, Wayland's portal by keysym).
use kalino_agent_core::{
    keys::{self, Modifier},
    wire::{bad, Error},
};
use xkeysym::{key, Keysym};

pub fn modifier(m: Modifier) -> Option<u32> {
    Some(match m {
        Modifier::Control => key::Control_L,
        Modifier::Shift => key::Shift_L,
        Modifier::Alt => key::Alt_L,
        Modifier::Win => key::Super_L,
        Modifier::Function => return None,
    })
}
pub fn symbol(name: &str) -> Result<u32, Error> {
    if let Some(m) = keys::modifier(name).and_then(modifier) {
        return Ok(m);
    }
    if name.chars().count() == 1 {
        return Ok(Keysym::from_char(name.chars().next().unwrap()).raw());
    }
    let k = keys::canonical(name);
    Ok(match k.as_str() {
        "return" => key::Return,
        "escape" => key::Escape,
        "tab" => key::Tab,
        "space" => key::space,
        "backspace" => key::BackSpace,
        "delete" => key::Delete,
        "insert" => key::Insert,
        "home" => key::Home,
        "end" => key::End,
        "pageup" => key::Page_Up,
        "pagedown" => key::Page_Down,
        "left" => key::Left,
        "right" => key::Right,
        "up" => key::Up,
        "down" => key::Down,
        "capslock" => key::Caps_Lock,
        "numlock" => key::Num_Lock,
        "scrolllock" => key::Scroll_Lock,
        "pause" => key::Pause,
        "printscreen" => key::Print,
        "menu" => key::Menu,
        "volumeup" => key::XF86_AudioRaiseVolume,
        "volumedown" => key::XF86_AudioLowerVolume,
        "mute" => key::XF86_AudioMute,
        _ => match k.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
            Some(n @ 1..=24) => key::F1 + n - 1,
            _ => return bad(format!("unknown key {name}")),
        },
    })
}
