import Foundation

/// A host event (protocol/schema.json, hostEvent): what the page in the agent's window asks of the app that holds it,
/// done there and never sent to the core.
public enum HostEvent: String, CaseIterable {
    case stop                                 // stop what is under way, as Esc does (the core hears it)
    case quit                                 // quit Kalino
    case hide                                 // hide the window (its close button)
    case minimize                             // minimize it to the Dock
    case layout                               // show it docked at the side ("as": "panel"), large ("window") or
                                              // tucked into the island ("island")
    case permissions                          // open where a permission is given ("open": its key)
    case listen                               // start or stop hearing the user ("on")
    case drag                                 // move the window with the pointer, from a press on its head
    case unfold                               // from the island: show the window again
    case fit                                  // from the island: its size ("width", "height")
    case folder                               // choose a folder setting's folder ("name") in the system's chooser
    case shortcut                             // take the next key pressed as the shortcut to be heard by
    case key                                  // a key pressed in the window ("code", "down")
}

/// What the core shows (protocol/schema.json, show), each message named by the one key it has: a state has "state",
/// a line of the conversation "chat", and so on.
public enum Shown: String, CaseIterable {
    case state, chat, caption, providers, download, config
}

/// The settings the app applies itself, by their names in the config message (protocol/schema.json, setting): whether
/// the user is heard all the time, and the keys they tap to be heard. Only the core keeps them: the app sends it a
/// change (configure) and applies what config says.
public enum Setting {
    public static let alwaysListen = "always_listen"
    public static let listenKey = "listen_key"

    private static func item(_ message: [String: Any], _ name: String) -> [String: Any]? {
        (message["config"] as? [[String: Any]])?.first { $0["name"] as? String == name }
    }

    /// A setting's value in a config message (nil where it has none).
    public static func value(_ message: [String: Any], _ name: String) -> Any? {
        item(message, name)?["value"]
    }

    /// Whether a setting in a config message is at its default (one it does not carry is not).
    public static func atDefault(_ message: [String: Any], _ name: String) -> Bool {
        guard let i = item(message, name), let now = i["value"], let first = i["default"] else {
            return false
        }
        let written = { (v: Any) in try? JSONSerialization.data(withJSONObject: ["v": v], options: [.sortedKeys]) }
        return written(now) != nil && written(now) == written(first)
    }

    /// The event that has the core keep a setting at `value` (protocol/schema.json, configure).
    public static func configure(_ name: String, _ value: Any) -> [String: Any] {
        ["kind": "configure", "name": name, "value": value]
    }
}

/// Kalino's update as a providers message names it (protocol/schema.json, status's update).
public enum Update {
    /// The later version the message names, which the menu's item updates to: empty where it names none; nil for a
    /// message that is no providers message.
    public static func newer(_ message: [String: Any]) -> String? {
        guard let status = message[Shown.providers.rawValue] as? [String: Any] else {
            return nil
        }
        return (status["update"] as? [String: Any])?["version"] as? String ?? ""
    }
}

/// A view of the page the app tells it to show (protocol/schema.json, hostMessage: {"host": {"view"}}).
public enum HostView: String, CaseIterable {
    case conversation, settings
}

/// The page in the agent's window (client/ui) and the agent, talking as protocol/ says. The page knows its host only as
/// window.kalino, which the agent puts in before anything of the page's runs (host, from protocol/host.js): the user's
/// language and its lines, send(event) and on(handler). What the page sends comes to the agent as JSON text under one
/// name (handler) and goes where it belongs (route): a host event is the agent's own to do, every other event goes to
/// the inbox for the core as it is. The core's messages go to the page as they are, in order, and with them the app's
/// own (which view to show) (ShowLog, showing).
public enum Bridge {
    /// The name the page's messages come under: window.webkit.messageHandlers.kalino.
    public static let handler = "kalino"
    /// What the agent calls in the page to hand it the core's messages, which the host's file defines (hostFile).
    static let deliver = "__kalinoShow"

    /// Where an event from the page goes.
    public enum Route {
        case host(HostEvent, [String: Any])   // the app's own to do: its kind, and the event as it came
        case inbox([String: Any])             // for the core, as it came
        case dropped                          // no event: not a JSON object with a kind
    }

    /// Where what the page sent goes: its JSON text (send posts each event so), or the object itself.
    public static func route(_ body: Any) -> Route {
        let event = (body as? String).flatMap { try? JSONSerialization.jsonObject(with: Data($0.utf8)) } ?? body
        guard let event = event as? [String: Any], let kind = event["kind"] as? String, !kind.isEmpty else {
            return .dropped
        }
        return HostEvent(rawValue: kind).map { .host($0, event) } ?? .inbox(event)
    }

    /// What a message from the core is; nil for one that is none of them (the overlay's own: {} clears it).
    public static func kind(of message: [String: Any]) -> Shown? {
        Shown.allCases.first { message[$0.rawValue] != nil }
    }

    /// The most lines of the core's the page is shown (protocol/schema.json, hostMessage's core).
    public static let coreLines = 20

    /// The app's message that has the page show a view.
    public static func view(_ view: HostView) -> [String: Any] {
        ["host": ["view": view.rawValue]]
    }

    /// The app's message with how it stands: the permissions still missing (by their keys, the Mac's Permissions'),
    /// whether the user is heard now and all the time (`ear`: listening is whether any sound reaches the core, so true
    /// whenever always is), the keys that start and stop the listening (in the user's language), and whether the core
    /// it runs runs, with the last lines it printed (at most `coreLines`, newest last); what is nil is left out.
    public static func standing(missing: [String]? = nil, ear: Ear? = nil, keys: String? = nil,
                                core: (running: Bool, lines: [String])? = nil) -> [String: Any] {
        var host: [String: Any] = [:]
        if let core {
            host["core"] = ["running": core.running, "lines": Array(core.lines.suffix(coreLines))] as [String: Any]
        }
        if let missing {
            host["permissions"] = ["missing": missing]
        }
        if let heard = ear?.told {
            host["listening"] = heard.listening
            host["always"] = heard.always
        }
        if let keys {
            host["keys"] = keys
        }
        return ["host": host]
    }

    /// An object or an array as JSON text to put in a script: JSON is JavaScript but for two characters it allows in a
    /// string (U+2028, U+2029, line ends to JavaScript before ES2019), written here as escapes. nil for what is not
    /// JSON.
    public static func json(_ value: Any) -> String? {
        guard JSONSerialization.isValidJSONObject(value), let data = try? JSONSerialization.data(withJSONObject: value)
        else {
            return nil
        }
        return String(decoding: data, as: UTF8.self).replacingOccurrences(of: "\u{2028}", with: "\\u2028")
            .replacingOccurrences(of: "\u{2029}", with: "\\u2029")
    }

    /// The script that hands the page messages from the core (each as `json` wrote it), in order; nil for none.
    public static func showing(_ messages: [String]) -> String? {
        messages.isEmpty ? nil : "window.\(deliver)([" + messages.joined(separator: ",") + "]);"
    }

    /// The file beside the page's index.html that makes window.kalino, the one for every app that holds the window:
    /// protocol/host.js, which the page's build puts there as it is.
    public static let hostFile = "host.js"

    /// The script that makes window.kalino before the page's own scripts run: the host's file (`script`, the text of
    /// hostFile) called with what the page is given, the language the core speaks to the user in and its lines
    /// (crates/languages.json, keyed by their English).
    public static func host(script: String, lang: String, texts: [String: String]) -> String {
        let given = json(["lang": lang, "texts": texts]) ?? #"{"lang":"en","texts":{}}"#
        var file = script
        while file.last?.isWhitespace == true {
            file.removeLast()
        }
        return "(" + file + ")(" + given + ");"
    }

    /// Where the page's files are: KALINO_UI when it is set; else, for a program in an app's bundle (Kalino.app's
    /// Contents/MacOS), the bundle's Contents/Resources/ui; else the folder ui beside the program (`program` its path,
    /// a link to it followed), where the packages put it.
    public static func folder(env: [String: String], program: String) -> String {
        if let set = env["KALINO_UI"], !set.isEmpty {
            return URL(fileURLWithPath: set).standardizedFileURL.path
        }
        if let app = App.bundle(of: program) {
            return app.appendingPathComponent("Contents/Resources/ui").path
        }
        return URL(fileURLWithPath: program).resolvingSymlinksInPath().deletingLastPathComponent()
            .appendingPathComponent("ui").path
    }
}

/// The core's messages for the page, kept so that a page that loads late, or loads again (its process ended), is given
/// what it would have been given as they came: the lines of the conversation in order, a line sent again under its key
/// where the page would rewrite it, and the latest of everything else (how the run stands, the providers, each
/// download, the words heard). The user's words under a key are rewritten in place only within the last stretch of
/// talk, the line the page rewrites (client/ui transcript.ts); after another line comes between, they are a line of
/// their own. A line with no words is given as it comes and not kept. While the page has loaded, each message goes to
/// it at once. The app's own messages go in the same order: how it stands (Bridge.standing), what each says the
/// latest, kept in one message where the first came and given again to a page that loads again; and the view it asks
/// for (Bridge.view), the latest in place of one before it, given once (a page that loads again starts in its own
/// first view).
public struct ShowLog {
    public static let most = 3000                // lines kept beyond the rest; the oldest go first
    private struct Entry {
        var slot: String                         // what a later message rewrites: its kind, a line's key
        var text: String                         // the message as JSON
        var line = false                         // a line of the conversation
        var breaks = false                       // a line of anything but the user's words: a stretch of talk ends
        var once = false                         // the app's own, given to the page once
    }
    private var kept: [Entry] = []
    private var at: [String: Int] = [:]          // the latest entry of each slot
    private var stretch = 0                      // where the last stretch of the user's talk begins in kept
    private var lines = 0                        // lines with no key so far, each a slot of its own
    private var standing: [String: Any] = [:]    // what the app has said of how it stands, the latest of each
    public private(set) var loaded = false

    public init() {}

    /// The messages kept, in the order a page loading now is given them.
    public var messages: [String] {
        kept.map(\.text)
    }

    /// A message from the core, or the app's own: kept, and while the page has loaded the script that gives it to the
    /// page now.
    public mutating func take(_ message: [String: Any]) -> String? {
        guard let text = Bridge.json(message) else {
            return nil
        }
        if var said = message["host"] as? [String: Any] {
            let view = said.removeValue(forKey: "view")
            said.removeValue(forKey: "over")         // where the pointer is now: no state a page loading again is given
            if !said.isEmpty, let kept = Bridge.json(["host": standing.merging(said) { _, new in new }]) {
                standing.merge(said) { _, new in new }
                put(Entry(slot: "host", text: kept), inPlace: true)
            }
            if let view, !loaded, let asked = Bridge.json(["host": ["view": view]]) {
                put(Entry(slot: "host view", text: asked, once: true), inPlace: true)
            }
        } else if let kind = Bridge.kind(of: message) {
            keep(kind, message, text)
        } else {
            return nil
        }
        return loaded ? Bridge.showing([text]) : nil
    }

    /// The page has loaded: the script that gives it everything kept, in order (nil: nothing yet).
    public mutating func load() -> String? {
        loaded = true
        let script = Bridge.showing(messages)
        if kept.contains(where: \.once) {
            kept.removeAll(where: \.once)
            index()
        }
        return script
    }

    /// The page is going (it loads again): what comes meanwhile is kept for when it has.
    public mutating func unload() {
        loaded = false
    }

    private mutating func keep(_ kind: Shown, _ message: [String: Any], _ text: String) {
        var slot = kind.rawValue
        var inPlace = true
        var breaks = false
        if kind == .download {
            slot += " " + (((message["download"] as? [String: Any])?["id"] as? String) ?? "")
        } else if kind == .chat {
            let line = message["chat"] as? [String: Any] ?? [:]
            guard !(line["text"] as? String ?? "").isEmpty else {
                return
            }
            let key = line["key"] as? String ?? ""
            let user = line["who"] as? String == "user"
            lines += key.isEmpty ? 1 : 0
            slot = key.isEmpty ? "line \(lines)" : (user ? "user " : "keyed ") + key
            inPlace = !key.isEmpty && (!user || (at[slot] ?? -1) >= stretch)
            breaks = !user
        }
        put(Entry(slot: slot, text: text, line: kind == .chat, breaks: breaks), inPlace: inPlace)
    }

    /// An entry in place of the latest of its slot, where it may be and there is one; else after the rest.
    private mutating func put(_ e: Entry, inPlace: Bool) {
        if inPlace, let i = at[e.slot] {
            kept[i].text = e.text
            return
        }
        at[e.slot] = kept.count
        kept.append(e)
        if e.breaks {
            stretch = kept.count
        }
        if kept.count > ShowLog.most + ShowLog.most / 4 {
            trim()
        }
    }

    /// The oldest lines out, down to `most` of everything kept; the rest of what is kept stays.
    private mutating func trim() {
        var out = kept.count - ShowLog.most
        kept.removeAll { e in
            guard out > 0, e.line else {
                return false
            }
            out -= 1
            return true
        }
        index()
    }

    /// Where each slot's latest entry is, and the last stretch of talk, found again in what is kept.
    private mutating func index() {
        at = [:]
        stretch = 0
        for (i, e) in kept.enumerated() {
            at[e.slot] = i
            if e.breaks {
                stretch = i + 1
            }
        }
    }
}
