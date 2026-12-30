#if os(macOS)
import AppKit
import Foundation
import KalinoCore
import QuartzCore

/// What the agent shows on the screen: a status line, a ring where it is about to act, and a subtitle at the bottom
/// with the words heard as the user speaks, after a sound-wave sign (it fades a few seconds after the last ones), or a
/// hint from the menu bar. The status line is in the menu bar, where the front app's menus, the notch and the icons
/// leave it free (Bar), in the bar's own type and colour; with no room there, or the bar hidden, at the top of the
/// screen under it. A window above everything that lets every click through and is left out of the agent's own picture
/// (the capture leaves this app's windows out), so the model never sees it, and nothing in the menu bar moves aside for
/// it. It covers the display in use: the main one until the agent says another (show). With the island, the status
/// line and the words heard are the island's.
final class Overlay {
    private var window: NSWindow?
    private var covered = Display(id: String(CGMainDisplayID()), x: 0, y: 0, w: 0, h: 0, main: true)
    private let ring = CAShapeLayer()
    private let inBar = Words(.bar)
    private let underBar = Words(.underBar)
    private let subtitle = Words(.subtitle)
    private var line = ""                      // the status line as it shows, "" for none
    private var hide: DispatchWorkItem?
    private var hideLine: DispatchWorkItem?
    private var hideCaption: DispatchWorkItem?
    var island = false
    static let lineStays = 3.0                 // seconds a status line stays, but for acting and choosing
    static let captionStays = 4.0              // seconds the subtitle stays after the last words came
    static let barless = 32                    // points the status line keeps clear at the top with the bar hidden (a
                                               // notch reaches down so far)

    /// The menu bar as read last (Bar): the status line moves to where it has room now. On the main thread.
    var bar = Bar.Reading() {
        didSet { place() }
    }

    /// The menu bar's look, light or dark as what is behind it makes it: the status line in it takes its colour. On the
    /// main thread.
    var barLook: NSAppearance? {
        didSet { inBar.appearance = barLook }
    }

    /// Make the window; on the main thread.
    func setUp() {
        guard let screen = NSScreen.screens.first else {         // the one global coordinates start at
            return
        }
        let w = NSWindow(contentRect: screen.frame, styleMask: .borderless, backing: .buffered, defer: false)
        w.isOpaque = false
        w.backgroundColor = .clear
        w.hasShadow = false
        w.ignoresMouseEvents = true
        w.level = .screenSaver
        w.collectionBehavior = [.canJoinAllSpaces, .stationary, .fullScreenAuxiliary, .ignoresCycle]
        w.sharingType = .none
        w.contentView = content(screen.frame.size)
        w.orderFrontRegardless()
        window = w
    }

    /// What the window holds: the ring, the status line in both its places and the subtitle, all hidden.
    private func content(_ size: NSSize) -> NSView {
        let view = NSView(frame: NSRect(origin: .zero, size: size))
        view.wantsLayer = true
        ring.fillColor = NSColor.clear.cgColor
        ring.strokeColor = NSColor.systemBlue.cgColor
        ring.lineWidth = 3
        ring.path = CGPath(ellipseIn: CGRect(x: -18, y: -18, width: 36, height: 36), transform: nil)
        ring.isHidden = true
        view.layer?.addSublayer(ring)
        for words in [inBar, underBar, subtitle] {
            view.addSubview(words)
        }
        return view
    }

    /// The screen of a display, by its id; the main one (the one global coordinates start at) when it is not there.
    private static func screen(of id: String) -> NSScreen? {
        let key = NSDeviceDescriptionKey("NSScreenNumber")
        return NSScreen.screens.first { ($0.deviceDescription[key] as? NSNumber).map { String($0.uint32Value) } == id }
            ?? NSScreen.screens.first
    }

    /// Cover the display in use again once the displays changed (one plugged in or out, a new size), or another is in
    /// use; on the main thread. The ring and the subtitle are placed from the view's size as they come, the status
    /// line moves at once.
    func follow() {
        guard let w = window, let screen = Overlay.screen(of: covered.id), w.frame != screen.frame else {
            return
        }
        w.setFrame(screen.frame, display: true)
        w.contentView?.frame = NSRect(origin: .zero, size: screen.frame.size)
        place()
    }

    /// {"status", "label", "ring": [x, y], "box": [x, y, w, h]} in global points from the main display's top left,
    /// over the display in use (`on`); {} clears. {"caption"} alone sets the subtitle and leaves the rest as it is.
    func show(_ what: [String: Any], on: Display) {
        DispatchQueue.main.async { [self] in
            if on.id != covered.id || on.box != covered.box {
                covered = on
                follow()
            }
            take(what)
        }
    }

    /// What show is given, on the main thread.
    private func take(_ what: [String: Any]) {
        guard let height = subtitle.superview?.bounds.height else {
            return
        }
        if let text = what["caption"] as? String {
            if !island {
                say(text, heard: true)
            }
            if what.count == 1 {
                return
            }
        } else if what.isEmpty {
            say("", heard: false)
        }
        let status = what["status"] as? String ?? ""
        let state = what["state"] as? String ?? ""
        let label = what["label"] as? String ?? ""
        let text = island || CoreState.idle(state) && label.isEmpty ? ""
            : [status, label].filter { !$0.isEmpty }.joined(separator: Lang.tr(": "))
        tell(text, stays: CoreState.acts(state) ? nil : Overlay.lineStays)
        var at: CGPoint?
        let ring = (what["ring"] as? [Any] ?? []).compactMap { Wire.number($0) }
        let box = (what["box"] as? [Any] ?? []).compactMap { Wire.number($0) }
        if ring.count == 2 {
            at = CGPoint(x: ring[0] - covered.x, y: ring[1] - covered.y)
        } else if box.count == 4 {
            at = CGPoint(x: box[0] + box[2] / 2 - covered.x, y: box[1] + box[3] / 2 - covered.y)
        }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        if let at {
            self.ring.position = CGPoint(x: at.x, y: height - at.y)
            self.ring.isHidden = false
        } else {
            self.ring.isHidden = true
        }
        CATransaction.commit()
        hide?.cancel()
        hide = later(1.5) { [weak self] in self?.ring.isHidden = true }
    }

    /// A hint from the menu bar in the subtitle's place (no sound-wave sign: no one said it); "" hides it. From any
    /// thread.
    func hint(_ text: String) {
        DispatchQueue.main.async { [self] in say(text, heard: false) }
    }

    /// On the main thread in `seconds`, unless cancelled.
    private func later(_ seconds: Double, _ what: @escaping () -> Void) -> DispatchWorkItem {
        let item = DispatchWorkItem(block: what)
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds, execute: item)
        return item
    }

    /// The status line, for `stays` seconds (nil: until the next); "" takes it away. On the main thread.
    private func tell(_ text: String, stays: Double?) {
        hideLine?.cancel()
        hideLine = nil
        line = text
        place()
        if !text.isEmpty, let stays {
            hideLine = later(stays) { [weak self] in self?.tell("", stays: nil) }
        }
    }

    /// The status line where there is room for it as the menu bar stands: in it, or under it; on a display other than
    /// the main one, whose menu bar is the one read, under the top of it.
    private func place() {
        guard let size = inBar.superview?.bounds.size else {
            return
        }
        let whole = inBar.size(line)
        let reading = covered.main ? bar : Bar.Reading()
        if !line.isEmpty, let at = reading.room?.place(Double(whole.width)) {
            let y = size.height - CGFloat(bar.middle) - whole.height / 2
            inBar.show(line, in: NSRect(x: at.from, y: y, width: at.width, height: whole.height).integral)
            underBar.show("")
        } else {
            let s = underBar.size(line, most: size.width * 0.6)
            let top = CGFloat(reading.strip?.y1 ?? Overlay.barless) + 8
            inBar.show("")
            underBar.show(line, in: NSRect(x: (size.width - s.width) / 2, y: size.height - top - s.height,
                                           width: s.width, height: s.height).integral)
        }
    }

    /// The subtitle: `text` at the bottom middle, at most three quarters of the screen wide, after a sound-wave sign
    /// when they are words `heard`; "" hides it. On the main thread.
    private func say(_ text: String, heard: Bool) {
        hideCaption?.cancel()
        guard let size = subtitle.superview?.bounds.size else {
            return
        }
        let s = subtitle.size(text, heard: heard, most: size.width * 0.75)
        subtitle.show(text, heard: heard, in: NSRect(x: (size.width - s.width) / 2, y: 90, width: s.width,
                                                     height: s.height).integral)
        if !text.isEmpty {
            hideCaption = later(Overlay.captionStays) { [weak self] in self?.subtitle.show("") }
        }
    }

    /// The overlay as it lies over a screen of this size with this menu bar, once it has been shown each of `what`
    /// (show) and, last, a hint: for a picture of it (Sample).
    static func sample(_ size: NSSize, bar: Bar.Reading, look: NSAppearance?, _ what: [[String: Any]],
                       hint: String = "") -> NSView {
        let o = Overlay()
        let view = o.content(size)
        (o.barLook, o.bar) = (look, bar)
        what.forEach(o.take)
        if !hint.isEmpty {
            o.say(hint, heard: false)
        }
        return view
    }
}

/// One line of words on the overlay, fading in and out: in the menu bar in the bar's own type and colour, elsewhere
/// white on a dark rounded back, after a sound-wave sign when they were heard. One too long for its room is cut with an
/// ellipsis: at its end, or the subtitle at its start, whose latest words count.
final class Words: NSView {
    enum Place {
        case bar, underBar, subtitle
    }

    static let fade = 0.2                      // seconds
    private let font: NSFont
    private let pad: NSSize                    // around the words, inside the dark back
    private let cut: NSLineBreakMode
    private let backed: Bool
    private var text = ""
    private var heard = false

    init(_ place: Place) {
        switch place {
        case .bar:
            (font, pad, cut, backed) = (.menuBarFont(ofSize: 0), .zero, .byTruncatingTail, false)
        case .underBar:
            (font, pad, cut, backed) = (.menuBarFont(ofSize: 0), NSSize(width: 12, height: 5), .byTruncatingTail, true)
        case .subtitle:
            (font, pad, cut, backed) = (.systemFont(ofSize: 22, weight: .medium), NSSize(width: 16, height: 7),
                                        .byTruncatingHead, true)
        }
        super.init(frame: .zero)
        wantsLayer = true
        alphaValue = 0
    }

    required init?(coder: NSCoder) {
        return nil
    }

    private func words(_ text: String) -> NSAttributedString {
        let p = NSMutableParagraphStyle()
        p.lineBreakMode = cut
        p.alignment = cut == .byTruncatingHead ? .right : .left             // cut, up against the end that shows
        return NSAttributedString(string: text, attributes: [.font: font, .paragraphStyle: p, .foregroundColor: ink])
    }

    /// White on the dark back; in the menu bar black or white, as the bar writes its own words.
    private var ink: NSColor {
        let looks: [NSAppearance.Name] = [.aqua, .darkAqua, .vibrantLight, .vibrantDark]
        let dark = effectiveAppearance.bestMatch(from: looks).map { $0 == .darkAqua || $0 == .vibrantDark } ?? false
        return backed || dark ? .white : .black.withAlphaComponent(0.85)
    }

    /// The sound-wave sign before words that were heard, as tall as they are.
    private lazy var sign = NSImage(systemSymbolName: "waveform", accessibilityDescription: Lang.tr("Heard"))?
        .withSymbolConfiguration(.init(pointSize: font.pointSize * 0.86, weight: .semibold)
            .applying(.init(paletteColors: [.white])))

    private func signRoom(_ heard: Bool) -> CGFloat {
        heard ? (sign?.size.width ?? 0) + font.pointSize * 0.45 : 0
    }

    /// How much room `text` takes, at most `most` wide.
    func size(_ text: String, heard: Bool = false, most: CGFloat = .infinity) -> NSSize {
        let s = words(Words.oneLine(text)).size()
        return NSSize(width: min(most, ceil(s.width) + 1 + signRoom(heard) + 2 * pad.width),
                      height: ceil(s.height) + 2 * pad.height)
    }

    /// The words on one line, whatever breaks they came with.
    private static func oneLine(_ text: String) -> String {
        text.split(whereSeparator: \.isNewline).joined(separator: " ")
    }

    /// Show `text` in `frame`, fading over from what was there; "" fades out.
    func show(_ text: String, heard: Bool = false, in frame: NSRect = .zero) {
        let on = !text.isEmpty
        if on {
            (self.text, self.heard) = (Words.oneLine(text), heard)
            self.frame = frame
            setAccessibilityElement(true)
            setAccessibilityRole(.staticText)
            setAccessibilityLabel(heard ? Lang.tr("Heard") : nil)
            setAccessibilityValue(self.text)
            needsDisplay = true
        } else {
            setAccessibilityElement(false)
        }
        guard window != nil else {                    // a sample: no one to see it fade
            alphaValue = on ? 1 : 0
            return
        }
        NSAnimationContext.runAnimationGroup { c in
            c.duration = Words.fade
            animator().alphaValue = on ? 1 : 0
        }
    }

    override func draw(_ dirtyRect: NSRect) {
        guard !text.isEmpty else {
            return
        }
        if backed {
            NSColor.black.withAlphaComponent(0.7).setFill()
            NSBezierPath(roundedRect: bounds, xRadius: bounds.height / 2, yRadius: bounds.height / 2).fill()
        }
        if heard, let sign {
            sign.draw(in: NSRect(x: pad.width, y: (bounds.height - sign.size.height) / 2, width: sign.size.width,
                                 height: sign.size.height))
        }
        var room = bounds.insetBy(dx: pad.width, dy: pad.height)
        room.size.width -= signRoom(heard)
        room.origin.x += signRoom(heard)
        words(text).draw(in: room)
    }
}
#endif
