#if os(macOS)
import CoreGraphics
import Foundation
import AppKit
import KalinoCore
import QuartzCore

/// The trigger key on a Mac: the key events Watch's keyboard tap sees, the user's own, handed to TriggerKey (which
/// decides) and its outcome acted on; a combination (TriggerKey.Chord) is a hot key of the system's instead (HotKey),
/// which the app in front does not get. On the main thread.
final class Trigger {
    private var key: TriggerKey
    private var chord: HotKey?
    private var combination: Shortcut?
    private var kept: [Int]
    /// The key codes the next key press gives, while capturing.
    private var captured: (([Int]) -> Void)?
    private var captures = 0                       // captures begun, the latest one's number
    private let fired: () -> Void
    private let twice: () -> Void

    init(codes: [Int], fired: @escaping () -> Void, twice: @escaping () -> Void) {
        key = TriggerKey(codes: [])
        kept = []
        self.fired = fired
        self.twice = twice
        self.codes = codes
    }

    var codes: [Int] {
        get { kept }
        set {
            kept = newValue
            (chord, combination) = (nil, nil)
            key.together = TriggerKey.Together.of(newValue)?.mods ?? []
            if !key.together.isEmpty {
                key.codes = []
            } else if let c = TriggerKey.Chord.of(newValue) {
                key.codes = []
                let kinds: [Modifier: NSEvent.ModifierFlags] = [.control: .control, .option: .option, .shift: .shift,
                                                                .command: .command]
                let letter = Keys.ansi.first { Int($0.value) == c.key }.map { String($0.key) } ?? ""
                let flags = NSEvent.ModifierFlags(c.mods.compactMap { kinds[$0] })
                let shortcut = Shortcut(letter: letter, code: c.key, flags: flags)
                combination = shortcut
                chord = HotKey(shortcut) { [weak self] in
                    self?.fired()
                }
            } else {
                key.codes = Set(newValue)
            }
        }
    }

    /// Whether the keys work: a combination another app holds does not.
    var works: Bool {
        combination == nil || chord != nil
    }

    /// The next key pressed goes to `then` (its codes) instead of acting, within `Trigger.captureFor` seconds: a
    /// capture the user walked away from does not take a key pressed in another app later.
    func capture(then: @escaping ([Int]) -> Void) {
        captured = then
        key.capturing = true
        captures += 1
        let mine = captures
        DispatchQueue.main.asyncAfter(deadline: .now() + Trigger.captureFor) { [weak self] in
            guard let self, captures == mine, key.capturing else {
                return
            }
            key.capturing = false
            captured = nil
        }
    }

    /// How long a capture waits for a key.
    static let captureFor = 15.0

    /// A key press or modifier change the user made; true when it was the trigger's (not the user's hand).
    func saw(_ type: CGEventType, _ event: CGEvent) -> Bool {
        let code = Int(event.getIntegerValueField(.keyboardEventKeycode))
        if !key.capturing, type == .keyDown, combination?.pressed(code: Int64(code), flags: event.flags) == true {
            return true                         // the combination, which its hot key acts on
        }
        let at = CACurrentMediaTime()
        let e: TriggerKey.Event = type == .flagsChanged
            ? .modifier(code: code, flags: event.flags.rawValue, at: at)
            : .key(code: code, flags: event.flags.rawValue,
                   repeating: event.getIntegerValueField(.keyboardEventAutorepeat) != 0, at: at)
        switch key.see(e) {
        case .none:
            return false
        case .mine:
            return true
        case .fired:
            fired()
            return true
        case .twice:
            twice()
            return true
        case let .captured(codes):
            let then = captured
            captured = nil
            then?(codes)
            return true
        }
    }
}
#endif
