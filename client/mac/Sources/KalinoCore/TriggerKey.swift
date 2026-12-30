/// The key the user taps to start and stop being heard, as QVoice has it, decided from the key events alone (the
/// Mac side hands them over: KalinoMac's Trigger): a modifier tapped alone (pressed and let go within `tap`
/// seconds, nothing else held, its twin on the other side not held) or an ordinary key (an F-key, the Menu key)
/// pressed bare; tapped again within `again` seconds, twice. Or modifiers pressed together and let go (Together),
/// such as ⌃⌥. Or a combination (Chord), such as ⌃⌥M, which the app registers as a hot key of the system's
/// (KalinoMac's Trigger), so it is not seen here. Codes are the Mac's virtual
/// key codes (Keys), flags a CGEvent's flags as their raw bits.
public struct TriggerKey {
    public static let tap = 0.45
    public static let again = 0.5
    public static let rightCommand = Int(Modifier.command.right!)   // the default: QVoice has the right Option
    public static let menuKey = 0x6E            // a PC keyboard's Menu key

    static let shift: UInt64 = 0x20000           // CGEventFlags: maskShift, maskControl, maskAlternate,
    static let control: UInt64 = 0x40000         // maskCommand, maskSecondaryFn
    static let option: UInt64 = 0x80000
    static let command: UInt64 = 0x100000
    static let fn: UInt64 = 0x800000
    static let chord = shift | control | option | command | fn
    static let withKey = shift | control | option | command   // with an ordinary key: the Mac sets Fn on F-keys

    /// A physical modifier key: its device bit in the flags, the flag it shares with its twin, the twin's bit.
    struct Side {
        let device: UInt64
        let shared: UInt64
        let twin: UInt64
        let name: String
    }

    static let sides: [Int: Side] = [
        Int(Modifier.option.right!): Side(device: 0x40, shared: option, twin: 0x20, name: "Right Option"),
        Int(Modifier.option.code): Side(device: 0x20, shared: option, twin: 0x40, name: "Left Option"),
        rightCommand: Side(device: 0x10, shared: command, twin: 0x08, name: "Right Command"),
        Int(Modifier.command.code): Side(device: 0x08, shared: command, twin: 0x10, name: "Left Command"),
        Int(Modifier.shift.right!): Side(device: 0x04, shared: shift, twin: 0x02, name: "Right Shift"),
        Int(Modifier.shift.code): Side(device: 0x02, shared: shift, twin: 0x04, name: "Left Shift"),
        Int(Modifier.control.right!): Side(device: 0x2000, shared: control, twin: 0x01, name: "Right Control"),
        Int(Modifier.control.code): Side(device: 0x01, shared: control, twin: 0x2000, name: "Left Control"),
        Int(Modifier.function.code): Side(device: fn, shared: fn, twin: 0, name: "Fn"),
    ]

    /// A key's name for the menu.
    public static func name(_ code: Int) -> String {
        if let s = sides[code] {
            return Lang.tr(s.name)
        }
        if code == menuKey {
            return Lang.tr("Menu key")
        }
        if let f = Keys.named.first(where: { Int($0.value) == code && $0.key.hasPrefix("f") }) {
            return f.key.uppercased()
        }
        if let k = Keys.named.first(where: { Int($0.value) == code }), let symbol = symbols[k.key] {
            return Lang.tr(symbol)
        }
        return Lang.tr("Key code {code}", ["code": "\(code)"])
    }

    /// Other keys as a Mac writes them in a shortcut.
    static let symbols = ["space": "Space", "return": "↩", "tab": "⇥", "backspace": "⌫", "delete": "⌦", "escape": "⎋",
                          "left": "←", "right": "→", "up": "↑", "down": "↓", "home": "↖", "end": "↘", "pageup": "⇞",
                          "pagedown": "⇟"]

    /// Keys typing needs, which make a poor trigger: letters, digits and signs, and the keys around them.
    public static func typing(_ code: Int) -> Bool {
        ["capslock", "escape", "return", "space", "tab", "backspace", "delete", "home", "end", "pageup", "pagedown",
         "left", "right", "up", "down"].contains { Keys.named[$0].map(Int.init) == code }
            || (0...50).contains(code)
    }

    public enum Event {
        case modifier(code: Int, flags: UInt64, at: Double)   // a modifier key pressed or let go (flags changed)
        case key(code: Int, flags: UInt64, repeating: Bool, at: Double)   // any other key pressed
    }

    public enum Outcome: Equatable {
        case none             // not the trigger's: the user's hand, as before
        case mine             // the trigger's (a half of its tap, or the capture's): not the user's hand
        case fired            // tapped: start or stop being heard
        case twice            // tapped again right after: be heard all the time
        case captured([Int])  // the keys pressed while capturing, to be the trigger from now on: one, a Chord's or Together's
    }

    /// Modifiers pressed together and let go with nothing else pressed, such as ⌃⌥: each by its kind (its left key's
    /// code), in the Mac's order, Fn first. Two or more codes, all modifiers.
    public struct Together: Equatable {
        public let mods: [Modifier]

        public static let order: [Modifier] = [.function, .control, .option, .shift, .command]

        /// The combination the shortcut's codes are; nil for anything else.
        public static func of(_ codes: [Int]) -> Together? {
            let mods = codes.compactMap { c in order.first { Int($0.code) == c } }
            guard codes.count > 1, mods.count == codes.count, mods == order.filter(mods.contains) else {
                return nil
            }
            return Together(mods: mods)
        }

        /// The kinds of modifier `flags` hold, in this order.
        static func held(_ flags: UInt64) -> [Modifier] {
            order.filter { flags & TriggerKey.flag($0) != 0 }
        }

        public var codes: [Int] {
            mods.map { Int($0.code) }
        }

        /// As a Mac writes it: ⌃⌥, Fn⌃.
        public var name: String {
            let symbols: [Modifier: String] = [.function: "Fn", .control: "⌃", .option: "⌥", .shift: "⇧", .command: "⌘"]
            return mods.compactMap { symbols[$0] }.joined()
        }
    }

    /// The name of the keys a shortcut's codes are: a combination as a Mac writes it, else each key's.
    public static func names(_ codes: [Int]) -> String {
        Chord.of(codes)?.name ?? Together.of(codes)?.name ?? codes.map { name($0) }.joined(separator: Lang.tr(" or "))
    }

    /// A combination: modifiers held, each by its kind (its left key's code, Modifier.code), then one other key. Kept
    /// as the shortcut's codes are, the modifiers first in the order the Mac writes them (⌃⌥⇧⌘), its key last; one
    /// code alone is a key tapped alone.
    public struct Chord: Equatable {
        public let mods: [Modifier]
        public let key: Int

        public static let order: [Modifier] = [.control, .option, .shift, .command]

        /// The combination the shortcut's codes are; nil for a key tapped alone.
        public static func of(_ codes: [Int]) -> Chord? {
            guard codes.count > 1, let key = codes.last, TriggerKey.sides[key] == nil else {
                return nil
            }
            let mods = codes.dropLast().compactMap { c in order.first { Int($0.code) == c } }
            guard mods.count == codes.count - 1, mods == order.filter(mods.contains) else {
                return nil
            }
            return Chord(mods: mods, key: key)
        }

        /// The kinds of modifier `flags` hold, in the Mac's order.
        static func held(_ flags: UInt64) -> [Modifier] {
            order.filter { flags & TriggerKey.flag($0) != 0 }
        }

        public var codes: [Int] {
            mods.map { Int($0.code) } + [key]
        }

        /// Whether it types text: Shift or Option, alone or together, with a key typing needs (a capital, a sign).
        public var types: Bool {
            Set(mods).isSubset(of: [.shift, .option]) && TriggerKey.typing(key)
        }

        /// As a Mac writes it: ⌃⌥M.
        public var name: String {
            let symbols: [Modifier: String] = [.control: "⌃", .option: "⌥", .shift: "⇧", .command: "⌘"]
            let letter = Keys.ansi.first { Int($0.value) == key }.map { String($0.key).uppercased() }
            return mods.compactMap { symbols[$0] }.joined() + (letter ?? TriggerKey.name(key))
        }
    }

    /// The flag a kind of modifier sets.
    static func flag(_ m: Modifier) -> UInt64 {
        switch m {
        case .control: return control
        case .option: return option
        case .shift: return shift
        case .command: return command
        case .function: return fn
        }
    }

    public var codes: Set<Int>
    /// Modifiers held together that act as the trigger (Together); none: `codes` are it.
    public var together: [Modifier] = []
    /// The next key pressed is captured instead of acting.
    public var capturing = false
    private var lastFlags: UInt64 = 0
    private var downCode: Int?                   // a trigger modifier held down alone
    private var downAt = 0.0
    private var firedAt = -Double.infinity       // the last tap, when it was not the second of two
    private var alone: Int?                      // while capturing, the one modifier pressed, by its own key's code
    private var peak: [Modifier] = []            // the modifiers held together since none were
    private var peakAt = 0.0                     // when the first of them was pressed
    private var spoiled = false                  // another key was pressed while they were held

    public init(codes: [Int]) {
        self.codes = Set(codes)
    }

    public mutating func see(_ e: Event) -> Outcome {
        switch e {
        case let .modifier(code, flags, at):
            defer { lastFlags = flags }
            let held = Together.held(flags)
            let first = peak.isEmpty
            if !held.isEmpty {
                peak = Together.order.filter { peak.contains($0) || held.contains($0) }
                peakAt = first ? at : peakAt
                alone = peak.count == 1 ? code : nil
            }
            let (was, clean) = (peak, !spoiled)
            if held.isEmpty {
                (peak, spoiled) = ([], false)
            }
            if capturing {
                guard held.isEmpty, clean, !was.isEmpty else {
                    return .mine
                }
                capturing = false
                defer { alone = nil }
                if was.count > 1 {
                    return .captured(Together(mods: was).codes)
                }
                return alone.map { .captured([$0]) } ?? .mine
            }
            if !together.isEmpty {
                guard held.isEmpty else {
                    return .mine
                }
                return was == together && clean && at - peakAt < TriggerKey.tap * 2 ? fire(at: at) : .mine
            }
            guard codes.contains(code), let s = TriggerKey.sides[code] else {
                downCode = nil
                return .none
            }
            if flags & s.device != 0 {
                let others = TriggerKey.chord & ~s.shared
                downCode = flags & others == 0 && flags & s.twin == 0 ? code : nil
                downAt = at
                return .mine
            }
            let tapped = downCode == code && at - downAt < TriggerKey.tap
            downCode = nil
            return tapped ? fire(at: at) : .mine
        case let .key(code, flags, repeating, at):
            downCode = nil                       // a key pressed while the modifier is held: a chord, not a tap
            spoiled = spoiled || !peak.isEmpty
            if capturing {
                capturing = false
                alone = nil
                return .captured(Chord.held(flags).map { Int($0.code) } + [code])
            }
            if codes.contains(code), TriggerKey.sides[code] == nil, !repeating, flags & TriggerKey.withKey == 0 {
                return fire(at: at)
            }
            return .none
        }
    }

    /// A tap at `at`: twice when it comes right after one, and the next tap starts over.
    private mutating func fire(at: Double) -> Outcome {
        let quick = at - firedAt < TriggerKey.again
        firedAt = quick ? -.infinity : at
        return quick ? .twice : .fired
    }
}

/// The core's states: the id /show sends with each status line (crates/base/src/protocol.rs, Overlay).
public enum CoreState: String, CaseIterable {
    case listening = "Listening"
    case acting = "Acting"
    case choosing = "Choose"
    case done = "Done"
    case paused = "Paused"
    case halted = "All paused"
    case resumed = "Resumed"
    case stopped = "Stopped"
    case stuck = "Stuck"
    case offline = "Offline, waiting to reconnect"
    case online = "Back online"

    /// Nothing under way: no state yet, or the core listening for a request (whether the user is heard is the menu
    /// bar's to say).
    public static func idle(_ id: String) -> Bool {
        id.isEmpty || CoreState(rawValue: id) == .listening
    }

    /// The core doing a step, or waiting for the user to choose.
    public static func acts(_ id: String) -> Bool {
        [.acting, .choosing].contains(CoreState(rawValue: id))
    }
}

/// What the menu bar shows, from where things stand: whether the user is heard (asked to be, or always), whether a
/// core is connected (it listens on /mic), and the core's last status (/show): its line, in the user's language,
/// and its state, the line's id (CoreState); and the later version the core's update names (Update.newer), empty
/// while it names none.
public struct MenuState {
    public var listening: Bool
    public var always: Bool
    public var connected: Bool
    public var status: String
    public var state: String
    public var newer = ""

    public init(listening: Bool, always: Bool, connected: Bool, status: String, state: String = "") {
        self.listening = listening
        self.always = always
        self.connected = connected
        self.state = state
        self.status = CoreState.idle(state) ? "" : status
    }

    public var hears: Bool {
        listening || always
    }

    public var acting: Bool {
        CoreState.acts(state)
    }

    /// The SF Symbol for how things stand, at the top of the menu (red while the user is heard).
    public var symbol: String {
        switch CoreState(rawValue: state) {
        case .acting, .choosing:
            return "cursorarrow.click.2"
        case .paused, .halted:
            return "pause.circle"
        case .stuck, .offline:
            return "exclamationmark.triangle"
        default:
            return !connected ? "bolt.slash" : hears ? "waveform" : "cursorarrow.rays"
        }
    }

    /// The line at the top of the menu.
    public var line: String {
        let heard = Lang.tr(always ? "Always listening" : listening ? "Listening" : "Not listening")
        let parts = [connected ? "" : Lang.tr("Not connected"), heard, status].filter { !$0.isEmpty }
        return parts.joined(separator: Lang.tr(", "))
    }

    /// The menu's item that updates Kalino: to the later version the core names, else a look for one.
    public var updateTitle: String {
        newer.isEmpty ? Lang.tr("Check for updates") : Lang.tr("Update to {version}", ["version": newer])
    }

    public func dict() -> [String: Any] {
        ["listening": listening, "always": always, "connected": connected, "hears": hears, "status": status, "state": state,
         "symbol": symbol, "red": hears, "line": line]
    }
}
