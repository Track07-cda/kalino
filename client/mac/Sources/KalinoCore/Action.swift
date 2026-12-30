import Foundation

/// One action as the host sends it: {"kind": ..., "target": ..., "args": {...}}, the fields of the core's Action
/// that say what to do (crates/wire/src/action.rs defines the kinds and their args). Points are in the points of the
/// display the action names (`display`), from its top left (Display.swift).
public struct Action {
    public let kind: String
    public let target: String
    public let args: [String: Any]
    /// The window its keys are for, as /focus names windows: it runs only with that window in front ("" for any).
    public let window: String
    /// The display its points are on, by its id: the one the picture the host decided on was of ("": the display of
    /// the agent's last reading).
    public let display: String

    /// The kinds the agent runs: every kind of the wire's KINDS (crates/wire/src/action.rs).
    public static let kinds: Set<String> = ["activate_app", "open_with", "press", "select", "set_value", "keys",
                                            "click", "move", "drag", "type", "scroll", "wait", "key_down",
                                            "key_up", "mouse_down", "mouse_up", "seq", Display.switchKind,
                                            Display.islandKind]
    /// The args each kind needs, as the protocol's ACTION_NEEDS has them.
    static let needs: [String: [String]] = ["activate_app": ["app"], "open_with": ["app"], "set_value": ["value"], "keys": ["combo"],
                                            "move": ["x", "y"], "drag": ["x", "y"], "type": ["text"],
                                            "scroll": ["amount"], "wait": ["seconds"], "key_down": ["key"],
                                            "key_up": ["key"], Display.switchKind: [Display.key],
                                            Display.islandKind: [Display.key]]
    /// Their target is an element ref from the last observation, or a file.
    static let targeted: Set<String> = ["press", "select", "set_value", "open_with"]

    public init(kind: String, target: String = "", args: [String: Any] = [:], window: String = "",
                display: String = "") {
        self.kind = kind
        self.target = target
        self.args = args
        self.window = window
        self.display = display
    }

    /// An action from its JSON form, checked as the protocol checks a step.
    public init(json: Any) throws {
        guard let d = json as? [String: Any], let kind = d["kind"] as? String else {
            throw AgentError.bad("an action is {\"kind\": ..., \"args\": {...}}")
        }
        self.init(kind: kind, target: d["target"] as? String ?? "", args: d["args"] as? [String: Any] ?? [:],
                  window: d["window"] as? String ?? "", display: d[Display.key] as? String ?? "")
        try check()
    }

    func check() throws {
        guard Action.kinds.contains(kind) else {
            throw AgentError.bad("unknown action \(kind)")
        }
        if kind == "seq" {
            let parts = steps
            if parts.isEmpty {
                throw AgentError.bad("seq without steps")
            }
            for s in parts {
                if s.kind == "seq" || Action.targeted.contains(s.kind) {
                    throw AgentError.bad("\(s.kind) cannot run in a seq")
                }
                try s.check()
            }
            return
        }
        if Action.targeted.contains(kind) && target.isEmpty {
            throw AgentError.bad("\(kind) needs a target")
        }
        let missing = (Action.needs[kind] ?? []).filter { args[$0] == nil }
        if !missing.isEmpty {
            throw AgentError.bad("\(kind) needs args \(missing)")
        }
    }

    /// What the action runs, in order: the steps of a seq, or the action itself.
    public var steps: [Action] {
        guard kind == "seq" else {
            return [self]
        }
        return (args["steps"] as? [Any] ?? []).compactMap { s in
            guard let d = s as? [String: Any] else {
                return nil
            }
            return Action(kind: d["kind"] as? String ?? "", target: d["target"] as? String ?? "",
                          args: d["args"] as? [String: Any] ?? [:])
        }
    }

    public func number(_ key: String) -> Double? {
        Wire.number(args[key])
    }

    public func int(_ key: String) -> Int? {
        Wire.int(args[key])
    }

    /// The most notches one scroll goes either way (crates/wire action.rs MOST_NOTCHES).
    public static let mostNotches = 50

    /// The notches a scroll of `amount` goes: as asked, mostNotches at most either way.
    public static func notches(_ amount: Int) -> Int {
        min(max(amount, -mostNotches), mostNotches)
    }

    /// How far the last of its scrolls cut short goes (POST /run's "scrolled"); nil where none was.
    public var cutShort: Int? {
        steps.filter { $0.kind == "scroll" }.compactMap { $0.int("amount") }
            .filter { Action.notches($0) != $0 }.last.map(Action.notches)
    }

    public func string(_ key: String) -> String? {
        if let s = args[key] as? String {
            return s
        }
        return args[key].map { "\($0)" }
    }

    /// The action with its points (its own x and y, and each step's) moved from the display `on` onto the desktop.
    public func onDesktop(_ on: Display) -> Action {
        let moved = { (args: [String: Any]) -> [String: Any] in
            guard let x = Wire.number(args["x"]), let y = Wire.number(args["y"]) else {
                return args
            }
            var out = args
            let p = on.onDesktop(x, y)
            out["x"] = p.x
            out["y"] = p.y
            return out
        }
        var args = moved(self.args)
        if let steps = args["steps"] as? [Any] {
            args["steps"] = steps.map { s -> Any in
                guard var d = s as? [String: Any], let a = d["args"] as? [String: Any] else {
                    return s
                }
                d["args"] = moved(a)
                return d
            }
        }
        return Action(kind: kind, target: target, args: args, window: window, display: display)
    }

    /// The point the action aims at, when it names one; nil means where the pointer is.
    public var point: (x: Double, y: Double)? {
        guard let x = number("x"), let y = number("y") else {
            return nil
        }
        return (x, y)
    }
}

public enum AgentError: Error, CustomStringConvertible {
    case bad(String)           // the request is wrong
    case unable(String)        // this desktop cannot do it now (a permission missing, an element gone)
    case stale(String)         // a control's ref no reading knows now (Controls.stale): "stale" in the answer

    public var description: String {
        switch self {
        case .bad(let why), .unable(let why), .stale(let why):
            return why
        }
    }
}

/// Plain JSON values as Foundation hands them over, on a Mac and on Linux alike.
public enum Wire {
    /// A number as a whole one; nil for one too large for it (converted all the same, it would end the program).
    public static func int(_ v: Any?) -> Int? {
        number(v).flatMap { Int(exactly: $0.rounded()) }
    }

    public static func number(_ v: Any?) -> Double? {
        switch v {
        case let n as Int:
            return Double(n)
        case let n as Double:
            return n
        case let n as NSNumber:
            return n.doubleValue
        case let s as String:
            return Double(s)
        default:
            return nil
        }
    }

    public static func flag(_ v: Any?) -> Bool {
        switch v {
        case let b as Bool:
            return b
        case let n as NSNumber:
            return n.boolValue
        case let s as String:
            return ["1", "true", "yes"].contains(s.lowercased())
        default:
            return false
        }
    }

    public static func encode(_ value: Any) -> [UInt8] {
        (try? JSONSerialization.data(withJSONObject: value, options: [])).map { [UInt8]($0) }
            ?? Array("{\"ok\": false, \"error\": \"an answer that is not JSON\"}".utf8)
    }

    public static func decode(_ bytes: [UInt8]) throws -> [String: Any] {
        if bytes.isEmpty {
            return [:]
        }
        guard let d = try JSONSerialization.jsonObject(with: Data(bytes)) as? [String: Any] else {
            throw AgentError.bad("the body is not a JSON object")
        }
        return d
    }
}
