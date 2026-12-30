import Foundation

/// The controls the model is shown beside each screenshot (GET /observe?elements=1, a look's, GET /elements): what of
/// the front window and its app's open menus and popups acts or says something, read by the walk /near makes
/// (Nearby.walk: on the screen, inside the window and whatever scrolls what it holds) in the order a screen reader
/// reads, nothing empty and unnamed, at most `most` of them, for at most `budget` seconds; partial when either cut the
/// reading short. Each is named by a ref (Refs) that a click or typing may give in place of a point. No secure field's
/// value is ever given (shownValue).
public enum Controls {
    public static let most = 150
    public static let budget = 0.08
    /// The longest an answer waits for its reading (Readings), whatever app is in front.
    public static let longest = 1.0
    /// The elements a reading visits at most: far more than it keeps, so its budget is what stops a long one.
    public static let visits = 3000
    /// The roles of the elements that act: shown when they have a label or a value. Any other element is shown by its
    /// label; a static text by its value too.
    public static let acting: Set<String> = ["AXButton", "AXCheckBox", "AXRadioButton", "AXPopUpButton", "AXMenuButton",
                                             "AXTextField", "AXTextArea", "AXComboBox", "AXRow", "AXCell", "AXLink",
                                             "AXMenuItem", "AXTab", "AXDisclosureTriangle", "AXSlider", "AXIncrementor",
                                             "AXSearchField"]

    /// Whether an element's name is that of a part of a web page, never of a control to click: a landmark (its subrole),
    /// as Linux's agent passes a landmark by as a panel. On Excalidraw "Canvas actions" names the corner with the zoom
    /// and undo buttons; the model clicked its middle, where none is (12-28). Its name is not read, so neither the list
    /// nor a click by name finds it; what it holds is read as before.
    public static func place(subrole: String) -> Bool {
        subrole.hasPrefix("AXLandmark")
    }

    /// What the Mac marks as secure: a password field (its subrole; its role, in an app that says so there).
    public static let secure: Set<String> = ["AXSecureTextField"]

    /// The value an element's reading gives: none for a secure field, whatever its value is.
    public static func shownValue(role: String, subrole: String, value: String) -> String {
        secure.contains(role) || secure.contains(subrole) ? "" : value
    }

    /// Roles whose element, named, says all that it holds: a link's label has the words of its text, its heading and
    /// its pictures (on a page of Google's results, a quarter of what the list held was a link's words again).
    public static let saying: Set<String> = ["AXLink"]

    /// Whether an element says all that it holds (saying): what it holds is listed only where it acts.
    public static func says<Node>(_ e: Nearby.Element<Node>) -> Bool {
        saying.contains(e.role) && !e.label.isEmpty
    }

    /// Whether the model is shown an element: one with a label, or one that acts or is a static text with a value;
    /// inside one that says all it holds (`said`), one that acts alone.
    public static func keeps<Node>(_ e: Nearby.Element<Node>, said: Bool = false) -> Bool {
        if said && !acting.contains(e.role) {
            return false
        }
        return !e.label.isEmpty || (!e.value.isEmpty && (acting.contains(e.role) || e.role == "AXStaticText"))
    }

    /// The controls under `roots` (the app's open menus and popups, then its front window: Nearby.front) on `screen`,
    /// read from `start` on `clock`, in the order a screen reader reads them.
    public static func read<Node>(roots: [Node], screen: CGRect, start: Double, clock: () -> Double = monotonic,
                                  element: (Node) -> Nearby.Element<Node>?)
        -> (seen: [Nearby.Seen<Node>], partial: Bool) {
        Nearby.walk(from: roots, in: screen, screen: screen, limit: visits, most: most, budget: budget, start: start,
                    clock: clock, order: .reading, says: { says($0) }, keeps: { keeps($0, said: $1) },
                    element: element)
    }

    /// The answer a reading gives: its controls and their refs as each answer carries them, {"elements": [{"ref",
    /// "role", "label", "value", "selected", "frame"}]}, with "elements_partial": true when it was cut short.
    public static func answer<Node>(_ read: (seen: [Nearby.Seen<Node>], partial: Bool), refs: Refs<Node>)
        -> [String: Any] {
        let named = refs.name(read.seen.map(\.node), whole: !read.partial)
        let found = zip(named, read.seen).map { ref, s -> [String: Any] in
            ["ref": ref, "role": s.element.role, "label": s.element.label, "value": s.element.value,
             "selected": s.element.selected, "frame": Nearby.box(s.shown)]
        }
        return read.partial ? ["elements": found, "elements_partial": true] : ["elements": found]
    }

    /// What a ref no reading knows (forgotten, or never given) answers: stale, for the core to act by name instead.
    public static func stale(_ ref: String) -> AgentError {
        .stale("no element \(ref) in the last readings")
    }
}

/// The refs controls are named by in readings of them: e1, e2, … The same control keeps its ref from one reading to
/// the next while it is there, so a reading in between (a wait polling for a control) leaves good the numbers the
/// model was shown; one that `kept` whole readings in a row have not seen is forgotten, and its ref then names nothing
/// (a stale ref). A reading cut short (by the cap or the budget) may stop before a control that is there: it ages
/// none, and what it found keeps its ref or gets one. Controls are told apart by `same`, found by `hash`. From any
/// thread.
public final class Refs<Node> {
    private let kept: Int
    private let hash: (Node) -> Int
    private let same: (Node, Node) -> Bool
    private let lock = NSLock()
    private var known: [String: (node: Node, seen: Int)] = [:]
    private var buckets: [Int: [String]] = [:]       // the refs of the known controls, by their hash
    private var reading = 0
    private var next = 1

    public init(kept: Int = 3, hash: @escaping (Node) -> Int, same: @escaping (Node, Node) -> Bool) {
        (self.kept, self.hash, self.same) = (kept, hash, same)
    }

    /// A reading's controls, in its order: the ref of each, a known control's own, a new one's the next number;
    /// `whole` when it was not cut short.
    public func name(_ nodes: [Node], whole: Bool) -> [String] {
        lock.withLock {
            if whole {
                reading += 1
            }
            let refs = nodes.map { node -> String in
                let h = hash(node)
                let mine = { (ref: String) in self.known[ref].map { k in self.same(k.node, node) } ?? false }
                if let ref = buckets[h, default: []].first(where: mine) {
                    known[ref]?.seen = reading
                    return ref
                }
                let ref = "e\(next)"
                next += 1
                known[ref] = (node, reading)
                buckets[h, default: []].append(ref)
                return ref
            }
            for (ref, k) in known where reading - k.seen >= kept {
                known[ref] = nil
                let h = hash(k.node)
                buckets[h]?.removeAll { $0 == ref }
                if buckets[h]?.isEmpty == true {
                    buckets[h] = nil
                }
            }
            return refs
        }
    }

    /// The control `ref` names, while it is known.
    public func node(_ ref: String) -> Node? {
        lock.withLock { known[ref]?.node }
    }
}

/// The readings of the controls (the list beside a picture, /elements, /near, /element), each on a thread of its own
/// and waited for at most a cap from its start: an app that answers Accessibility late or never (a file dialog in
/// front, 12-28: a look took 23 s) holds up no answer longer, which then goes without the reading. While one still runs
/// no other begins (nil at once), so readings of an app that hangs never pile up. From any thread.
public final class Readings {
    private let lock = NSLock()
    private var going = false

    public init() {}

    /// `read` begun on a thread of its own; nil while another is still going.
    public func begin<T>(_ read: @escaping () -> T) -> Reading<T>? {
        let free = lock.withLock { () -> Bool in
            guard !going else {
                return false
            }
            going = true
            return true
        }
        guard free else {
            return nil
        }
        let r = Reading<T>()
        Thread { [self] in
            let found = read()
            lock.withLock { going = false }
            r.finish(found)
        }.start()
        return r
    }
}

/// A reading begun (Readings.begin), and what it read once it has.
public final class Reading<T> {
    private let done = DispatchGroup()
    private let lock = NSLock()
    private var found: T?
    public let start = monotonic()

    init() {
        done.enter()
    }

    func finish(_ value: T) {
        lock.withLock { found = value }
        done.leave()
    }

    /// What it read, waited for until `cap` seconds after it began at most; nil when it had not read it by then (it
    /// goes on to its end, and no other reading begins meanwhile).
    public func wait(cap: Double) -> T? {
        guard done.wait(timeout: .now() + max(0, start + cap - monotonic())) == .success else {
            return nil
        }
        return lock.withLock { found }
    }
}
