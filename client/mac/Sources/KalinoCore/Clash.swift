import Foundation

/// A key combination as the keyboard presses it: its modifiers and the key's virtual code. Read from what the Mac
/// keeps of other shortcuts, to tell whether one of Kalino's is taken already.
public struct Clash: Hashable {
    public let mods: Set<Modifier>
    public let code: Int

    public init(mods: Set<Modifier>, code: Int) {
        (self.mods, self.code) = (mods, code)
    }

    /// The shortcut's combination (TriggerKey.Chord).
    public init(_ chord: TriggerKey.Chord) {
        self.init(mods: Set(chord.mods), code: chord.key)
    }

    /// A combo in the core's form ("cmd+alt+o"); nil for one that is not modifiers and one key.
    public init?(combo: String) {
        let c = Keys.combo(combo)
        guard c.keys.count == 1, let k = Keys.key(c.keys[0]) else {
            return nil
        }
        self.init(mods: Set(c.modifiers).union(k.shift ? [.shift] : []), code: Int(k.code))
    }

    /// The flags' bits of each modifier, as AppleSymbolicHotKeys and NSEvent keep them.
    static let bits: [(Modifier, UInt)] = [(.shift, 1 << 17), (.control, 1 << 18), (.option, 1 << 19), (.command, 1 << 20)]

    /// A system shortcut's parameters in AppleSymbolicHotKeys: its character, its key's code, its modifiers' bits.
    public init?(parameters: [Int]) {
        guard parameters.count == 3, parameters[1] >= 0, parameters[1] < 0xFFFF else {
            return nil
        }
        let flags = UInt(max(parameters[2], 0))
        self.init(mods: Set(Clash.bits.filter { flags & $0.1 != 0 }.map(\.0)), code: parameters[1])
    }

    /// A menu item's key equivalent as Accessibility reads it: its character (AXMenuItemCmdChar), the key's code
    /// where it has no character to show (AXMenuItemCmdVirtualKey), its modifiers (AXMenuItemCmdModifiers: shift 1,
    /// option 2, control 4, and 8 for no command); nil for an item with none.
    public init?(menuChar char: String?, virtualKey: Int?, modifiers: Int) {
        var mods: Set<Modifier> = modifiers & 8 == 0 ? [.command] : []
        for (bit, m) in [(1, Modifier.shift), (2, .option), (4, .control)] where modifiers & bit != 0 {
            mods.insert(m)
        }
        let shown = char.flatMap { $0.count == 1 ? $0.first : nil }
        var code: Int?
        if let c = shown, let u = c.unicodeScalars.first?.value, u > 0x20 || c == " ", !(0xF700...0xF8FF).contains(u),
           let k = Keys.key(c == " " ? "space" : c.isLetter ? String(c).lowercased() : String(c)) {
            code = Int(k.code)
            if k.shift {
                mods.insert(.shift)                 // a shifted sign: ⌘? is command-shift-slash
            }
        } else if let v = virtualKey, v > 0 {
            code = v
        }
        guard let code, !mods.isEmpty else {
            return nil
        }
        self.init(mods: mods, code: code)
    }

    /// The ids of the system's shortcuts that are on and press this (AppleSymbolicHotKeys, `hot`); `defaults` stand
    /// for those the Mac keeps no entry for, on as they come.
    public func system(_ hot: [String: Any], defaults: [(id: String, keys: String)]) -> [String] {
        var ids: [String] = []
        for (id, entry) in hot {
            guard let e = entry as? [String: Any], (e["enabled"] as? NSNumber)?.boolValue == true,
                  let p = (e["value"] as? [String: Any])?["parameters"] as? [NSNumber],
                  Clash(parameters: p.map(\.intValue)) == self else {
                continue
            }
            ids.append(id)
        }
        for d in defaults where hot[d.id] == nil && Clash(combo: d.keys) == self {
            ids.append(d.id)
        }
        return ids.sorted()
    }
}
