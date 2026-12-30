import Foundation
#if canImport(Glibc)
import Glibc
#endif

/// How long to wait before starting again a program that ended: 1, 2, 4 … seconds, at most `most`; from `first` again
/// once it had run `settled` seconds.
public struct Backoff {
    public let first: Double
    public let most: Double
    public let settled: Double
    private var wait: Double

    public init(first: Double = 1, most: Double = 30, settled: Double = 60) {
        self.first = first
        self.most = most
        self.settled = settled
        wait = first
    }

    /// The wait before the next start, the program having run `ran` seconds this time.
    public mutating func next(ran: Double) -> Double {
        if ran >= settled {
            wait = first
        }
        let now = wait
        wait = min(most, wait * 2)
        return now
    }
}

/// The last lines a program wrote, from the pieces its output comes in: a line cut between two pieces is one line once
/// its end has come.
public struct Tail {
    public let most: Int
    public private(set) var lines: [String] = []
    private var partial = Data()

    public init(most: Int = 20) {
        self.most = most
    }

    public mutating func put(_ piece: Data) {
        partial.append(piece)
        while let end = partial.firstIndex(of: 10) {
            lines.append(String(decoding: partial[partial.startIndex..<end], as: UTF8.self))
            partial = Data(partial[partial.index(after: end)...])
        }
        if lines.count > most {
            lines.removeFirst(lines.count - most)
        }
    }

    /// The lines, the one still being written last.
    public var all: [String] {
        Array((lines + (partial.isEmpty ? [] : [String(decoding: partial, as: UTF8.self)])).suffix(most))
    }

    public var text: String {
        all.joined(separator: "\n")
    }
}

/// A program the agent runs as its child and starts again each time it ends, after a wait that grows while it keeps
/// ending (Backoff): the core, for the app that holds the user's window. Its input is empty, its output kept, the last
/// lines of it (Tail), and it is told who its parent is in `KALINO_PARENT`, so it ends with the agent however the agent
/// ends. Stopped, it is asked to end (SIGTERM), then made to (SIGKILL) when it has not within the time given, and is
/// not started again; nor is a program that is not there (Kalino removed): `gone` says so; nor one that refuses how it
/// is started (an older core does not know the app's command: it ends at once, its usage said, as argparse ends a line
/// it cannot read: exit status 2), which `refusing` says and a line of its own says why. Run `once`, it is not started
/// again when it ends, and `finished` is told how it ended. Its state is behind its lock, and it starts and ends on its
/// own queue.
public final class Child: @unchecked Sendable {
    public static let parent = "KALINO_PARENT"
    /// The seconds within which a run that ends ended at once.
    public static let quick = 5.0
    public let program: String
    private let arguments: [String]
    private let environment: [String: String]
    private let queue = DispatchQueue(label: "kalino.child")
    private let lock = NSLock()
    private var backoff: Backoff
    private var process: Process?
    private var startedAt = 0.0
    private var stopping = false
    private var output = Tail(most: Bridge.coreLines)
    private var thisRun = Tail(most: Bridge.coreLines)  // what the run under way wrote
    private var drained = true                          // the run's output has all come (its end of file)
    private var starts = 0
    private var missing = false
    private var refused = false
    private let once: Bool
    /// Whether it runs now, each time that changes; on its own queue.
    public var changed: ((Bool) -> Void)?
    /// How a program run once ended: its exit status (-1: it did not start); on its own queue.
    public var finished: ((Int32) -> Void)?

    public init(program: String, arguments: [String], environment: [String: String], backoff: Backoff = Backoff(),
                once: Bool = false) {
        self.program = program
        self.arguments = arguments
        var env = environment
        env[Child.parent] = String(ProcessInfo.processInfo.processIdentifier)
        self.environment = env
        self.backoff = backoff
        self.once = once
    }

    /// The last lines it wrote, or why it could not be started.
    public var said: String {
        lock.withLock { output.text }
    }

    /// The same, line by line, the newest last.
    public var lines: [String] {
        lock.withLock { output.all }
    }

    /// How many times it has been started.
    public var started: Int {
        lock.withLock { starts }
    }

    public var running: Bool {
        lock.withLock { process?.isRunning ?? false }
    }

    /// Its program is not there: it is not started again.
    public var gone: Bool {
        lock.withLock { missing }
    }

    /// It ended at once refusing how it was started: it is not started again.
    public var refusing: Bool {
        lock.withLock { refused }
    }

    public func start() {
        queue.async { [self] in launch() }
    }

    /// Ask it to end and wait up to `within` seconds, then end it (and wait for it to be gone); it is not started
    /// again. From any thread.
    public func stop(within: Double = 3) {
        let p: Process? = lock.withLock {
            stopping = true
            return process
        }
        guard let p, p.isRunning else {
            return
        }
        p.terminate()
        let deadline = monotonic() + within
        while p.isRunning && monotonic() < deadline {
            Thread.sleep(forTimeInterval: 0.02)
        }
        if p.isRunning {
            kill(p.processIdentifier, SIGKILL)
            let reaped = monotonic() + 2
            while p.isRunning && monotonic() < reaped {
                Thread.sleep(forTimeInterval: 0.02)
            }
        }
    }

    /// On the queue.
    private func launch() {
        guard !lock.withLock({ stopping }) else {
            return
        }
        guard FileManager.default.isExecutableFile(atPath: program) else {
            lock.withLock {
                missing = true
                let why = Lang.tr("Kalino was not found at {path}: reinstall it", ["path": program])
                output.put(Data((why + "\n").utf8))
            }
            changed?(false)
            finished?(-1)
            return
        }
        let p = Process()
        p.executableURL = URL(fileURLWithPath: program)
        p.arguments = arguments
        p.environment = environment
        p.standardInput = FileHandle.nullDevice
        let pipe = Pipe()
        p.standardOutput = pipe
        p.standardError = pipe
        pipe.fileHandleForReading.readabilityHandler = { [weak self] h in
            let piece = h.availableData
            guard let self, !piece.isEmpty else {
                h.readabilityHandler = nil
                self?.lock.withLock { self?.drained = true }
                return
            }
            self.lock.withLock {
                self.output.put(piece)
                self.thisRun.put(piece)
            }
        }
        p.terminationHandler = { [weak self] _ in
            guard let self else {
                return
            }
            let status = p.terminationStatus
            self.queue.async { self.ended(status) }
        }
        lock.withLock {
            process = p
            starts += 1
            startedAt = monotonic()
            thisRun = Tail(most: Bridge.coreLines)
            drained = false
        }
        do {
            try p.run()
            changed?(true)
        } catch {
            pipe.fileHandleForReading.readabilityHandler = nil
            let why = Lang.tr("Kalino at {path} did not start: {error}", ["path": program, "error": "\(error)"])
            lock.withLock {
                output.put(Data((why + "\n").utf8))
                drained = true
            }
            ended(-1)
        }
    }

    /// It ended with `status` (or did not start): started again after the wait, unless stopped, run once, or it
    /// refused how it was started. Its last output is waited for a little first (it may come after its end). On the
    /// queue.
    private func ended(_ status: Int32) {
        let until = monotonic() + 0.5
        while !lock.withLock({ drained }) && monotonic() < until {
            Thread.sleep(forTimeInterval: 0.01)
        }
        let (stopped, ran, said) = lock.withLock { (stopping, monotonic() - startedAt, thisRun.all) }
        if !once && !stopped && status == 2 && ran < Child.quick && said.contains(where: { $0.hasPrefix("usage: ") }) {
            let why = Lang.tr("Kalino at {path} does not support how the app starts it and was not restarted: "
                              + "reinstall Kalino", ["path": program])
            lock.withLock {
                refused = true
                output.put(Data((why + "\n").utf8))
            }
        }
        changed?(false)
        if once {
            finished?(status)
            return
        }
        guard !stopped, !lock.withLock({ refused }) else {
            return
        }
        let wait = lock.withLock { backoff.next(ran: ran) }
        queue.asyncAfter(deadline: .now() + wait) { [weak self] in self?.launch() }
    }
}
