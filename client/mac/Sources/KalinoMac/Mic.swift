#if os(macOS)
import AVFoundation
import CoreAudio
import Foundation
import KalinoCore

/// The microphone as the recognizer wants it: 16 kHz mono 16-bit little-endian samples, handed over in 0.1 s
/// pieces as they are recorded, until the taker says stop. The hardware's own format is converted on the way. How
/// loud each piece is goes to Loudness.shared, for the menu bar. It follows the Mac's input device: when that changes
/// (AirPods put in or taken out) or its format does, the engine stops, and recording starts again from the device the
/// Mac uses now, the stream going on.
final class Mic {
    static let piece = 3200                         // bytes in 0.1 s
    static let silent = 2.0                         // seconds with no sound from the device before the stream ends
    private let lock = NSLock()
    private var busy = false

    func stream(_ take: ([UInt8]) -> Bool) throws {
        lock.lock()
        guard !busy else {
            lock.unlock()
            throw AgentError.unable("the microphone is already being streamed")
        }
        busy = true
        lock.unlock()
        defer {
            lock.lock()
            busy = false
            lock.unlock()
        }
        let pieces = Pieces()
        let moved = Moved()
        var engine = try Mic.started(into: pieces, tries: 1)
        moved.engine = engine
        let changed = NotificationCenter.default.addObserver(forName: .AVAudioEngineConfigurationChange, object: nil,
                                                             queue: nil) { note in
            if let e = note.object as? AVAudioEngine, e === moved.engine {
                moved.set()
            }
        }
        var device = AudioObjectPropertyAddress(mSelector: kAudioHardwarePropertyDefaultInputDevice,
                                                mScope: kAudioObjectPropertyScopeGlobal,
                                                mElement: kAudioObjectPropertyElementMain)
        let other: AudioObjectPropertyListenerBlock = { _, _ in moved.set() }
        let listening = AudioObjectAddPropertyListenerBlock(AudioObjectID(kAudioObjectSystemObject), &device, nil,
                                                            other) == noErr
        defer {
            NotificationCenter.default.removeObserver(changed)
            if listening {
                AudioObjectRemovePropertyListenerBlock(AudioObjectID(kAudioObjectSystemObject), &device, nil, other)
            }
            Mic.stop(engine)
        }
        var pending: [UInt8] = []
        var heard = monotonic()
        while true {
            if moved.take() {
                Mic.stop(engine)
                engine = try Mic.started(into: pieces, tries: 10)
                moved.engine = engine
                heard = monotonic()
            }
            guard let bytes = pieces.take(timeout: 0.2) else {
                if monotonic() - heard > Mic.silent {
                    throw AgentError.unable("the microphone stopped sending sound")
                }
                continue
            }
            heard = monotonic()
            pending += bytes
            while pending.count >= Mic.piece {
                let piece = Array(pending[0..<Mic.piece])
                Loudness.shared.put(piece)
                if !take(piece) {
                    return
                }
                pending.removeFirst(Mic.piece)
            }
        }
    }

    /// An engine recording the Mac's input device into `pieces`, its sound converted on the way; tried `tries` times,
    /// 0.2 s apart, as a device that has just come or gone may have no format for a moment.
    private static func started(into pieces: Pieces, tries: Int) throws -> AVAudioEngine {
        var why: Error = AgentError.unable("no microphone to record from (is Microphone allowed?)")
        for attempt in 0..<max(1, tries) {
            if attempt > 0 {
                Thread.sleep(forTimeInterval: 0.2)
            }
            let engine = AVAudioEngine()
            let input = engine.inputNode
            let hardware = input.outputFormat(forBus: 0)
            guard hardware.sampleRate > 0, hardware.channelCount > 0 else {
                continue
            }
            // no format given: the tap takes the device's as it is when installed. One given that the device changed
            // from meanwhile (AirPods coming or going) makes AVFAudio raise an Objective-C exception, which Swift does
            // not catch, and the agent ended (12-29); each buffer is converted from its own format instead
            let sound = Converting()
            input.installTap(onBus: 0, bufferSize: AVAudioFrameCount(hardware.sampleRate / 10), format: nil) { buf, _ in
                if let bytes = sound.bytes(buf) {
                    pieces.put(bytes)
                }
            }
            engine.prepare()
            do {
                try engine.start()
                return engine
            } catch {
                input.removeTap(onBus: 0)
                why = error
            }
        }
        throw why
    }

    private static func stop(_ engine: AVAudioEngine) {
        engine.inputNode.removeTap(onBus: 0)
        engine.stop()
    }
}

/// Whether the input device changed since the stream last looked, and the engine recording now: set from the
/// notice's thread, read by the stream's.
final class Moved: @unchecked Sendable {
    private let lock = NSLock()
    private var changed = false
    private var current: AVAudioEngine?

    var engine: AVAudioEngine? {
        get { lock.withLock { current } }
        set { lock.withLock { current = newValue } }
    }

    func set() {
        lock.withLock { changed = true }
    }

    /// Whether it changed, and from now on not.
    func take() -> Bool {
        lock.withLock {
            defer { changed = false }
            return changed
        }
    }
}

/// Sound of any format as 16 kHz mono 16-bit little-endian samples, a buffer at a time.
/// Buffers converted from whatever format each comes in (Resampled), the converter made anew when it changes. On the
/// tap's thread alone.
final class Converting: @unchecked Sendable {
    private var now: Resampled?

    func bytes(_ buf: AVAudioPCMBuffer) -> [UInt8]? {
        if now?.from != buf.format {
            now = Resampled(from: buf.format)
        }
        return now?.bytes(buf)
    }
}

final class Resampled {
    let from: AVAudioFormat
    private let want: AVAudioFormat
    private let converter: AVAudioConverter

    init?(from: AVAudioFormat) {
        guard let want = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 16000, channels: 1, interleaved: true),
              let converter = AVAudioConverter(from: from, to: want) else {
            return nil
        }
        (self.from, self.want, self.converter) = (from, want, converter)
    }

    func bytes(_ buf: AVAudioPCMBuffer) -> [UInt8]? {
        let room = AVAudioFrameCount(Double(buf.frameLength) * want.sampleRate / from.sampleRate) + 32
        guard let out = AVAudioPCMBuffer(pcmFormat: want, frameCapacity: room) else {
            return nil
        }
        var given = false
        var error: NSError?
        _ = converter.convert(to: out, error: &error) { _, status in
            if given {
                status.pointee = .noDataNow
                return nil
            }
            given = true
            status.pointee = .haveData
            return buf
        }
        guard error == nil, let samples = out.int16ChannelData else {
            return nil
        }
        return [UInt8](UnsafeRawBufferPointer(start: samples[0], count: Int(out.frameLength) * 2))
    }
}

/// Recorded pieces between the audio thread and the one sending them.
final class Pieces: @unchecked Sendable {
    private let cond = NSCondition()
    private var queue: [[UInt8]] = []

    func put(_ p: [UInt8]) {
        cond.lock()
        queue.append(p)
        cond.signal()
        cond.unlock()
    }

    func take(timeout: Double) -> [UInt8]? {
        let deadline = Date(timeIntervalSinceNow: timeout)
        cond.lock()
        defer { cond.unlock() }
        while queue.isEmpty {
            if !cond.wait(until: deadline) {
                return nil
            }
        }
        return queue.removeFirst()
    }
}
#endif
