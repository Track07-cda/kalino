#if os(macOS)
import AppKit
import Foundation
import ScreenCaptureKit

/// The recordings this agent has going through ScreenCaptureKit (the screen's pictures, what the computer plays), each
/// stopped before the agent ends, however it ends: quitting (the menu, ⌘Q, the Dock), or the core stopping it
/// (SIGTERM), or Ctrl-C (SIGINT). Left running, the system's recording service went on handing sound to a process that
/// was gone, and crashed each time Kalino quit (replayd, 12-27).
enum Recordings {
    private static let lock = NSLock()
    nonisolated(unsafe) private static var live: [ObjectIdentifier: SCStream] = [:]
    nonisolated(unsafe) private static var signals: [DispatchSourceSignal] = []

    /// A recording begun.
    static func add(_ s: SCStream) {
        lock.withLock { live[ObjectIdentifier(s)] = s }
    }

    /// A recording stopped by its owner.
    static func remove(_ s: SCStream) {
        lock.withLock { live[ObjectIdentifier(s)] = nil }
    }

    /// Every recording still going stopped, waiting at most `within` seconds for them all; any thread.
    static func stopAll(within: Double = 1) {
        let all = lock.withLock { () -> [SCStream] in
            defer { live = [:] }
            return Array(live.values)
        }
        guard !all.isEmpty else {
            return
        }
        let done = DispatchSemaphore(value: 0)
        Task {
            for s in all {
                try? await s.stopCapture()
            }
            done.signal()
        }
        _ = done.wait(timeout: .now() + within)
    }

    /// From now on the agent stops its recordings as it ends: as the app quits, and on SIGTERM or SIGINT, which quit
    /// it as its menu does (the app's core stopped too, in up to 5 s: Child.stop); on the main thread, once.
    static func stopOnEveryEnd() {
        NotificationCenter.default.addObserver(forName: NSApplication.willTerminateNotification, object: nil,
                                               queue: nil) { _ in
            stopAll()
        }
        for number in [SIGTERM, SIGINT] {
            signal(number, SIG_IGN)                      // handled below, on the main queue, not by default
            let source = DispatchSource.makeSignalSource(signal: number, queue: .main)
            source.setEventHandler {
                Ending.now(within: 8)                    // the recordings stopped as it terminates (above)
            }
            source.resume()
            signals.append(source)
        }
    }
}

/// The agent ending as the app quits, from any thread: through NSApp.terminate on the main queue, so all that runs as
/// the app terminates runs (the recordings stopped, the pages' controls handed back as they were found:
/// Windows.webControlsEnd); and ended all the same `within` seconds later, should the main thread not get to it.
public enum Ending {
    public static func now(within: Double) {
        DispatchQueue.global().asyncAfter(deadline: .now() + within) {
            exit(0)
        }
        DispatchQueue.main.async {
            NSApp?.terminate(nil)
        }
    }
}
#endif
