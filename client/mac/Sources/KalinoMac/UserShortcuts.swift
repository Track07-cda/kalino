#if os(macOS)
import AppKit
import Foundation
import KalinoCore

/// The shortcuts the user set for menu items (System Settings > Keyboard > Keyboard Shortcuts > App Shortcuts), for
/// every app and for the app in front. A combo that presses one of them runs that menu item, whatever the model
/// meant by it: command-L, for a browser's address bar, locks the screen where the user set it to Lock Screen. Such a
/// combo is not pressed; the model is told what it would have done.
enum UserShortcuts {
    /// Menu item titles by key equivalent ("@l"), read from the user's settings now.
    static func set(app: String?) -> [(title: String, keys: String)] {
        let domains = [UserDefaults.globalDomain] + (app.map { [$0] } ?? [])
        return domains.flatMap { domain -> [(title: String, keys: String)] in
            let d = UserDefaults.standard.persistentDomain(forName: domain)?["NSUserKeyEquivalents"] as? [String: String]
            return (d ?? [:]).map { (title: $0.key, keys: $0.value) }
        }
    }

    /// The system's own shortcuts a model presses, by their id in com.apple.symbolichotkeys: their keys as the core
    /// writes them, and what they do.
    static let system: [(id: String, keys: String, does: String)] = [
        ("64", "cmd+space", "Spotlight"), ("65", "cmd+alt+space", "a Finder search window"),
        ("60", "ctrl+space", "the previous input source"), ("61", "ctrl+alt+space", "the next input source"),
        ("28", "cmd+shift+3", "a screenshot"), ("30", "cmd+shift+4", "a screenshot of an area"),
        ("184", "cmd+shift+5", "the screenshot and recording tools"), ("32", "ctrl+up", "Mission Control"),
    ]

    /// What the model is told before it presses anything (the core's brief): the keys the user set for a menu item
    /// in every app (System Settings, Keyboard, App Shortcuts, All Applications), which the agent does not press
    /// (taken), by their keys alone (what the menu item is called is the user's own words, and stays on the Mac: the
    /// review of 12-25); and the system's own shortcuts a model presses that the user turned off, which do nothing,
    /// with what they do. [{"keys", "off"}, {"keys", "does", "off"}], 20 at most. A shortcut set for one app alone is
    /// caught when it is pressed.
    static func told() -> [[String: Any]] {
        var out: [[String: Any]] = []
        for (_, keys) in set(app: nil).sorted(by: { $0.keys < $1.keys }) {
            if let combo = Keys.written(keys) {
                out.append(["keys": combo, "off": false])
            }
        }
        let hot = UserDefaults.standard.persistentDomain(forName: "com.apple.symbolichotkeys")?["AppleSymbolicHotKeys"]
            as? [String: Any] ?? [:]
        for s in system {
            if let e = hot[s.id] as? [String: Any], (e["enabled"] as? NSNumber)?.boolValue == false {
                out.append(["keys": s.keys, "does": s.does, "off": true])
            }
        }
        return Array(out.prefix(20))
    }

    /// Whether a combo would run a menu item the user set it for, in place of its usual work.
    static func taken(_ combo: String) -> Bool {
        let app = NSWorkspace.shared.frontmostApplication?.bundleIdentifier
        return set(app: app).contains { Keys.presses(combo, $0.keys) }
    }

    /// Seconds the apps' menus are read for, at most, to find who presses a combination.
    static let menusFor = 4.0
    /// The attributes of a menu element read at once: its key equivalent, its title and what is under it.
    private static let asked = [kAXMenuItemCmdCharAttribute, kAXMenuItemCmdVirtualKeyAttribute,
                                kAXMenuItemCmdModifiersAttribute, kAXTitleAttribute, kAXChildrenAttribute] as CFArray

    /// The apps with menus running now, the one in front first, Kalino left out: their process ids and names. On the
    /// main thread.
    static func apps() -> [(pid: pid_t, name: String)] {
        let me = ProcessInfo.processInfo.processIdentifier, front = NSWorkspace.shared.frontmostApplication
        return NSWorkspace.shared.runningApplications
            .filter { $0.activationPolicy == .regular && $0.processIdentifier != me }
            .sorted { a, _ in a == front }
            .map { ($0.processIdentifier, $0.localizedName ?? "") }
    }

    /// Who presses `clash` besides Kalino: macOS (a system shortcut that is on, or one the user set for a menu item in
    /// every app), or one of `apps` (apps()), by its name and the menu item's; nil for none. Reads the apps' menus:
    /// not on the main thread.
    static func user(of clash: Clash, apps: [(pid: pid_t, name: String)]) -> (app: String, item: String)? {
        let hot = UserDefaults.standard.persistentDomain(forName: "com.apple.symbolichotkeys")?["AppleSymbolicHotKeys"]
            as? [String: Any] ?? [:]
        if !clash.system(hot, defaults: system.map { ($0.id, $0.keys) }).isEmpty {
            return ("macOS", "")
        }
        if let item = set(app: nil).first(where: { Keys.written($0.keys).flatMap(Clash.init(combo:)) == clash }) {
            return ("macOS", item.title)
        }
        let until = monotonic() + menusFor
        for app in apps where monotonic() < until {
            let root = AXUIElementCreateApplication(app.pid)
            AXUIElementSetMessagingTimeout(root, 0.3)
            var bar: CFTypeRef?
            guard AXUIElementCopyAttributeValue(root, kAXMenuBarAttribute as CFString, &bar) == .success,
                  let bar, CFGetTypeID(bar) == AXUIElementGetTypeID() else {
                continue
            }
            if let item = item(of: clash, under: bar as! AXUIElement, depth: 0, until: until) {
                return (app.name, item)
            }
        }
        return nil
    }

    /// The title of the menu item under `el` whose key equivalent is `clash`, menus and submenus looked through.
    private static func item(of clash: Clash, under el: AXUIElement, depth: Int, until: Double) -> String? {
        var got: CFArray?
        guard depth < 7, monotonic() < until,
              AXUIElementCopyMultipleAttributeValues(el, asked, [], &got) == .success,
              let values = got as? [Any], values.count == 5 else {
            return nil
        }
        let value = { (i: Int) -> Any? in CFGetTypeID(values[i] as CFTypeRef) == AXValueGetTypeID() ? nil : values[i] }
        let char = value(0) as? String, key = (value(1) as? NSNumber)?.intValue
        if char != nil || key != nil,
           Clash(menuChar: char, virtualKey: key, modifiers: (value(2) as? NSNumber)?.intValue ?? 0) == clash {
            return value(3) as? String ?? ""
        }
        for child in value(4) as? [AXUIElement] ?? [] {
            if let found = item(of: clash, under: child, depth: depth + 1, until: until) {
                return found
            }
        }
        return nil
    }

    /// What the user is told of keys someone else presses (user(of:)).
    static func said(_ keys: String, _ user: (app: String, item: String)) -> String {
        user.item.isEmpty ? Lang.tr("{keys} is used by {app}", ["keys": keys, "app": user.app])
            : Lang.tr("{keys} is used by {app} ({item})", ["keys": keys, "app": user.app, "item": user.item])
    }
}
#endif
