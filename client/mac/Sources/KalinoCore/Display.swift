import Foundation

/// One of the computer's displays, and the rules for the one in use, the same as the wire's
/// (crates/wire/src/display.rs). Each picture the agent sends is of one display, and every point of the agent's API
/// (an action's, a window's box, a control's frame, the overlay's ring) is in that display's points from its top left,
/// the picture's pixels. Its box is in the desktop's own units: on a Mac, points from the main display's top left.
public struct Display: Equatable {
    /// The key that names the display a request's points are on, by its id; in a reading, the display its picture is
    /// of.
    public static let key = "display"
    /// The key of a reading's displays, the main one first (ordered).
    public static let listKey = "displays"
    /// The key of a reading's display that holds most of the front window, by its id ("" when no window is in front).
    public static let frontKey = "front_display"
    /// The action that has the pictures after it show another display: args {"display": n}, n its number (from 1,
    /// as a reading lists them), or `follow`.
    public static let switchKind = "switch_display"
    /// The number switch_display takes for the display of the front window, as by default.
    public static let follow = 0
    /// The action that moves Kalino's own island: args {"display": n} and `at`, where on that display its top middle
    /// goes as fractions of its width and height (crates/wire/src/display.rs).
    public static let islandKind = "move_island"
    public static let atKey = "at"

    /// How the system names it, the same while it stays connected: its CGDirectDisplayID.
    public var id: String
    public var x: Double, y: Double, w: Double, h: Double
    /// The desktop's units in one of the display's logical units: 1 on a Mac, whose desktop is in points.
    public var unit = 1.0
    /// Pixels in one logical unit (2 on a Retina display).
    public var scale = 1.0
    /// The display with the menu bar.
    public var main = false

    public init(id: String, x: Double, y: Double, w: Double, h: Double, unit: Double = 1, scale: Double = 1,
                main: Bool = false) {
        (self.id, self.x, self.y, self.w, self.h) = (id, x, y, w, h)
        (self.unit, self.scale, self.main) = (unit, scale, main)
    }

    /// A number as JSON: a whole one as an integer, as the desktops write their boxes.
    static func written(_ v: Double) -> Any {
        v.isFinite && v.rounded() == v && abs(v) < 9e15 ? Int(v) as Any : v as Any
    }

    public var json: [String: Any] {
        ["id": id, "x": Display.written(x), "y": Display.written(y), "w": Display.written(w), "h": Display.written(h),
         "unit": Display.written(unit), "scale": Display.written(scale), "main": main]
    }

    /// A display as json writes it; nil when it lacks a part, or has no size.
    public init?(json: Any?) {
        guard let d = json as? [String: Any], let id = d["id"] as? String,
              let x = Wire.number(d["x"]), let y = Wire.number(d["y"]), let w = Wire.number(d["w"]),
              let h = Wire.number(d["h"]) else {
            return nil
        }
        self.init(id: id, x: x, y: y, w: w, h: h, unit: Wire.number(d["unit"]) ?? 1,
                  scale: Wire.number(d["scale"]) ?? 1, main: d["main"] as? Bool ?? false)
        guard w > 0, h > 0, unit > 0, scale > 0 else {
            return nil
        }
    }

    /// Its size in logical units, the space its picture and points are in.
    public var size: (width: Double, height: Double) {
        ((w / unit).rounded(), (h / unit).rounded())
    }

    /// A point of the display (logical units from its top left) on the desktop.
    public func onDesktop(_ px: Double, _ py: Double) -> (x: Double, y: Double) {
        (x + px * unit, y + py * unit)
    }

    /// A point of the desktop in the display's logical units from its top left (off it where it lies elsewhere).
    public func onDisplay(_ dx: Double, _ dy: Double) -> (x: Double, y: Double) {
        ((dx - x) / unit, (dy - y) / unit)
    }

    /// A box with "x", "y", "w" and "h" on the desktop, as the display has it; what it lacks stays as it is.
    public func boxOnDisplay(_ b: [String: Any]) -> [String: Any] {
        var out = b
        if let bx = Wire.number(b["x"]), let by = Wire.number(b["y"]) {
            let p = onDisplay(bx, by)
            out["x"] = Display.written(p.x)
            out["y"] = Display.written(p.y)
        }
        for k in ["w", "h"] {
            if let n = Wire.number(b[k]) {
                out[k] = Display.written(n / unit)
            }
        }
        return out
    }

    /// How much of a box on the desktop lies on the display.
    public func overlap(_ b: CGRect) -> Double {
        let across = min(b.maxX, x + w) - max(b.minX, x), down = min(b.maxY, y + h) - max(b.minY, y)
        return max(across, 0) * max(down, 0)
    }

    public func holds(_ p: CGPoint) -> Bool {
        p.x >= x && p.x < x + w && p.y >= y && p.y < y + h
    }

    /// Its box on the desktop.
    public var box: CGRect {
        CGRect(x: x, y: y, width: w, height: h)
    }

    /// Displays in the order they are numbered (from 1): the main one first, then from left to right, top to bottom.
    public static func ordered(_ list: [Display]) -> [Display] {
        list.sorted { a, b in a.main != b.main ? a.main : a.x != b.x ? a.x < b.x : a.y < b.y }
    }

    /// The display the agent shows of `list` (ordered): the one whose id is `chosen` (the host's, "" for none) while it
    /// is there; else the one holding most of `front` (the front window's box on the desktop); else the one with the
    /// pointer; else the main one.
    public static func choose(_ list: [Display], chosen: String, front: CGRect?, pointer: CGPoint?) -> Display? {
        if !chosen.isEmpty, let d = list.first(where: { $0.id == chosen }) {
            return d
        }
        if let front {
            var best: Display?
            var area = 0.0
            for d in list where d.overlap(front) > area {
                (best, area) = (d, d.overlap(front))
            }
            if let best {
                return best
            }
        }
        if let pointer, let d = list.first(where: { $0.holds(pointer) }) {
            return d
        }
        return list.first(where: { $0.main }) ?? list.first
    }

    /// The display that holds most of a box on the desktop (the front window's), of `list`; nil when none holds any.
    public static func holding(_ list: [Display], _ b: CGRect) -> Display? {
        choose(list, chosen: "", front: b, pointer: nil).flatMap { $0.overlap(b) > 0 ? $0 : nil }
    }
}
