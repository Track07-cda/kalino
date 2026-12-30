#if os(macOS)
import CoreMedia
import CoreVideo
import Foundation
import KalinoCore
import ScreenCaptureKit

/// The display in use as a stream of frames (ScreenCaptureKit), at one pixel a point, without the pointer. A frame
/// comes only when something on the screen was redrawn, so each one is a redraw, the Mac's counterpart of X's
/// DAMAGE: the agent waits on them for free and copies a frame out only when it looks. The agent's own windows
/// (the overlay) are left out of the picture; its icon in the main display's menu bar is drawn into it all the same,
/// so each frame of the main display covers it (Redraws.own). The stream follows the display asked for: when another
/// one is asked for, or it changes size, it captures that one afresh, so the picture is always of the display whose
/// points the actions are on.
final class Capture: NSObject, SCStreamOutput, SCStreamDelegate {
    let redraws = Redraws()
    private let queue = DispatchQueue(label: "kalino.capture", qos: .userInteractive)
    static let restart = 3.0                             // seconds a look waits for a stream started afresh
    private let lock = NSLock()
    private var stream: SCStream?
    private var latest: CVPixelBuffer?
    private var problem: String?
    private var shown: Captured?                         // the display the stream captures
    private var starting = false                         // a stream is being started
    private var wanted = CGMainDisplayID()               // the display asked for last

    /// A display as the stream captures it: its id and its size in points.
    struct Captured: Equatable {
        let id: CGDirectDisplayID
        let width: Int
        let height: Int

        /// A display as it is now.
        static func of(_ id: CGDirectDisplayID) -> Captured {
            let b = CGDisplayBounds(id)
            return Captured(id: id, width: Int(b.width), height: Int(b.height))
        }
    }

    var running: Bool {
        lock.lock()
        defer { lock.unlock() }
        return stream != nil && latest != nil
    }

    var failure: String? {
        lock.lock()
        defer { lock.unlock() }
        return problem
    }

    /// Start capturing the display `id` (the one asked for last when nil), or start again when the stream is on
    /// another display, or on this one at another size, or has stopped; nothing when it already captures that display
    /// as it is. Any thread.
    func follow(_ id: CGDirectDisplayID? = nil) {
        let old: SCStream?? = lock.withLock {
            if let id {
                wanted = id
            }
            guard !starting, stream == nil || shown != Captured.of(wanted) else {
                return .none
            }
            starting = true
            defer {
                stream = nil
                latest = nil
                shown = nil
            }
            return .some(stream)
        }
        guard case .some(let previous) = old else {
            return
        }
        Task {
            if let previous {
                Recordings.remove(previous)
                try? await previous.stopCapture()
            }
            await start()
            lock.withLock { starting = false }
        }
    }

    private func start() async {
        do {
            let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
            let id = lock.withLock { wanted }
            guard let display = content.displays.first(where: { $0.displayID == id }) else {
                throw AgentError.unable("display \(id) is not among those ScreenCaptureKit offers")
            }
            let own = content.applications.filter { $0.processID == getpid() }
            let filter = SCContentFilter(display: display, excludingApplications: own, exceptingWindows: [])
            let config = SCStreamConfiguration()
            config.width = display.width                 // points: one pixel a point, what the model is shown
            config.height = display.height
            config.pixelFormat = kCVPixelFormatType_32BGRA
            config.colorSpaceName = CGColorSpace.sRGB
            config.showsCursor = false                   // drawn into the picture instead; moving it is no change
            config.minimumFrameInterval = CMTime(value: 1, timescale: 60)
            config.queueDepth = 5
            let s = SCStream(filter: filter, configuration: config, delegate: self)
            try s.addStreamOutput(self, type: .screen, sampleHandlerQueue: queue)
            try await s.startCapture()
            Recordings.add(s)                            // stopped before the agent ends
            lock.withLock {
                stream = s
                shown = Captured(id: display.displayID, width: display.width, height: display.height)
                problem = nil
            }
        } catch {
            lock.withLock {
                problem = Permissions.screenAllowed() ? "screen capture failed: \(error)"
                    : "Screen Recording is not allowed for this app (System Settings > Privacy & Security)"
            }
        }
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer sampleBuffer: CMSampleBuffer,
                of type: SCStreamOutputType) {
        guard type == .screen, sampleBuffer.isValid,
              let all = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, createIfNecessary: false)
                as? [[SCStreamFrameInfo: Any]],
              let info = all.first,
              let raw = info[.status] as? Int, let status = SCFrameStatus(rawValue: raw), status == .complete,
              let pixels = sampleBuffer.imageBuffer else {
            return
        }
        let ours = lock.withLock {
            guard stream === self.stream else {          // a frame from the stream being replaced
                return false
            }
            latest = pixels                              // holds one of the stream's buffers until the next
            return true
        }
        if ours {
            let rects = (info[.dirtyRects] as? [NSDictionary] ?? []).compactMap { CGRect(dictionaryRepresentation: $0) }
            redraws.note(rects: rects)
        }
    }

    func stream(_ stream: SCStream, didStopWithError error: Error) {
        let ours = lock.withLock {
            guard stream === self.stream else {
                return false
            }
            self.stream = nil
            problem = "the screen stream stopped: \(error)"
            return true
        }
        if ours {
            DispatchQueue.global().asyncAfter(deadline: .now() + 1) { [weak self] in
                self?.follow()
            }
        }
    }

    /// The latest frame of the display `id`, copied out of the stream's buffer. When the stream is on another
    /// display, it starts on this one and the frame waits for its first picture, at most `Capture.restart` seconds.
    func grab(_ id: CGDirectDisplayID) throws -> Frame {
        follow(id)
        var buffer: CVPixelBuffer?
        var why: String?
        var again = true                                 // a start for another display was under way: this one's next
        let until = Date().addingTimeInterval(Capture.restart)
        while true {
            let asked = Captured.of(id)
            let (busy, there): (Bool, Bool) = lock.withLock {
                buffer = shown == asked ? latest : nil
                why = problem
                return (starting, shown == asked)
            }
            if buffer != nil || Date() >= until {
                break
            }
            if !busy && !there && again {
                again = false
                follow(id)
            } else if !busy && why != nil {
                break
            }
            Thread.sleep(forTimeInterval: 0.02)
        }
        guard let buffer else {
            throw AgentError.unable(why ?? "no picture of the screen yet")
        }
        CVPixelBufferLockBaseAddress(buffer, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
        guard let base = CVPixelBufferGetBaseAddress(buffer) else {
            throw AgentError.unable("the screen's buffer cannot be read")
        }
        let width = CVPixelBufferGetWidth(buffer), height = CVPixelBufferGetHeight(buffer)
        let row = CVPixelBufferGetBytesPerRow(buffer)
        var frame = Frame(width: width, height: height, bytesPerRow: row,
                          pixels: [UInt8](UnsafeRawBufferPointer(start: base, count: row * height)))
        if let own = redraws.own, id == CGMainDisplayID() {        // the icon is in the main display's menu bar
            frame.cover(own)
        }
        return frame
    }
}
#endif
