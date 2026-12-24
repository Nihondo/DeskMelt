@preconcurrency import AVFAudio
import AudioToolbox
import CoreAudio
import Foundation
import os

/// Captures everything the Mac plays except DeskMelt's own apps through a Core Audio process tap (macOS 14.2+): 5 ms
/// at a time, as soon as it is played, where ScreenCaptureKit hands over 20 ms about 55 ms late (S11 in the
/// development plan; on the Intel iMac the tap still waits for the HAL's safety offset, about 45–50 ms in all).
/// The tap alone clocks a private aggregate device, so the output device does not matter. Needs "System Audio
/// Recording" (`NSAudioCaptureUsageDescription`); without it the tap delivers silence.
/// Call `start` and `stop` on the pipeline's queue; samples are handed to `sampleHandler` there.
final class SystemAudioTap: @unchecked Sendable {
    typealias SampleHandler = (AVAudioPCMBuffer, _ captureTime: UInt64) -> Void

    private static let logger = Logger(subsystem: "com.dmng.deskmelt.DeskMeltServer", category: "audio")
    /// 5 ms at 48 kHz.
    private static let ioBufferFrames: UInt32 = 240

    private let queue: DispatchQueue
    /// The IO block runs here, not on `queue`: stopping the device waits for the block, which would deadlock there.
    private let ioQueue = DispatchQueue(label: "DeskMelt.systemAudioTap", qos: .userInteractive)
    private let sampleHandler: SampleHandler
    private var tap = AudioObjectID(kAudioObjectUnknown)
    private var aggregate = AudioObjectID(kAudioObjectUnknown)
    private var procID: AudioDeviceIOProcID?
    private var tapUID = ""

    init(queue: DispatchQueue, sampleHandler: @escaping SampleHandler) {
        self.queue = queue
        self.sampleHandler = sampleHandler
    }

    var isRunning: Bool { procID != nil }

    /// False when the tap cannot be made (the caller uses ScreenCaptureKit instead).
    func start() -> Bool {
        guard procID == nil else { return true }
        do {
            let format = try makeTap()
            try makeAggregate()
            try startIO(format: format)
            Self.logger.info("system audio tap: \(format.sampleRate, privacy: .public) Hz, \(format.channelCount, privacy: .public) ch")
            return true
        } catch {
            Self.logger.error("system audio tap unavailable: \(String(describing: error), privacy: .public)")
            stop()
            return false
        }
    }

    func stop() {
        if let procID {
            AudioDeviceStop(aggregate, procID)
            AudioDeviceDestroyIOProcID(aggregate, procID)
        }
        procID = nil
        if aggregate != kAudioObjectUnknown { AudioHardwareDestroyAggregateDevice(aggregate) }
        aggregate = AudioObjectID(kAudioObjectUnknown)
        if tap != kAudioObjectUnknown { AudioHardwareDestroyProcessTap(tap) }
        tap = AudioObjectID(kAudioObjectUnknown)
    }

    private struct Failure: Error {
        let step: String
        let status: OSStatus
    }

    private static func check(_ status: OSStatus, _ step: String) throws {
        guard status == noErr else { throw Failure(step: step, status: status) }
    }

    /// Everything but DeskMelt's own processes (a client on this Mac must not hear itself again), mixed to stereo.
    private func makeTap() throws -> AVAudioFormat {
        let description = CATapDescription(stereoGlobalTapButExcludeProcesses: Self.ownProcesses())
        description.name = "DeskMelt"
        description.isPrivate = true
        description.muteBehavior = .unmuted
        try Self.check(AudioHardwareCreateProcessTap(description, &tap), "create tap")
        var streamDescription = AudioStreamBasicDescription()
        var size = UInt32(MemoryLayout<AudioStreamBasicDescription>.size)
        var address = Self.address(kAudioTapPropertyFormat)
        try Self.check(AudioObjectGetPropertyData(tap, &address, 0, nil, &size, &streamDescription), "tap format")
        guard let format = AVAudioFormat(streamDescription: &streamDescription) else { throw Failure(step: "tap format", status: 0) }
        tapUID = description.uuid.uuidString
        return format
    }

    private func makeAggregate() throws {
        let description: [String: Any] = [
            kAudioAggregateDeviceNameKey: "DeskMelt",
            kAudioAggregateDeviceUIDKey: UUID().uuidString,
            kAudioAggregateDeviceIsPrivateKey: true,
            kAudioAggregateDeviceIsStackedKey: false,
            kAudioAggregateDeviceTapAutoStartKey: true,
            kAudioAggregateDeviceTapListKey: [[kAudioSubTapUIDKey: tapUID]],
        ]
        try Self.check(AudioHardwareCreateAggregateDevice(description as CFDictionary, &aggregate), "create aggregate device")
        var frames = Self.ioBufferFrames
        var address = Self.address(kAudioDevicePropertyBufferFrameSize)
        // Not fatal: the device's own buffer size only adds delay.
        _ = AudioObjectSetPropertyData(aggregate, &address, 0, nil, UInt32(MemoryLayout<UInt32>.size), &frames)
    }

    private func startIO(format: AVAudioFormat) throws {
        let bytesPerFrame = Int(format.streamDescription.pointee.mBytesPerFrame)
        try Self.check(AudioDeviceCreateIOProcIDWithBlock(&procID, aggregate, ioQueue) { [weak self] _, inputData, inputTime, _, _ in
            guard let self, bytesPerFrame > 0 else { return }
            let source = UnsafeMutableAudioBufferListPointer(UnsafeMutablePointer(mutating: inputData))
            guard let first = source.first, first.mDataByteSize > 0 else { return }
            let frames = first.mDataByteSize / UInt32(bytesPerFrame)
            // The data is only valid during the call; the pipeline works on its own queue.
            guard let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: frames) else { return }
            buffer.frameLength = frames
            let destination = UnsafeMutableAudioBufferListPointer(buffer.mutableAudioBufferList)
            for (index, part) in source.enumerated() where index < destination.count {
                guard let from = part.mData, let to = destination[index].mData else { continue }
                to.copyMemory(from: from, byteCount: Int(min(part.mDataByteSize, destination[index].mDataByteSize)))
            }
            // Host times are on the same clock as HostClock.
            let captureTime = inputTime.pointee.mFlags.contains(.hostTimeValid)
                ? AudioConvertHostTimeToNanos(inputTime.pointee.mHostTime) : clock_gettime_nsec_np(CLOCK_UPTIME_RAW)
            queue.async { [self] in
                guard procID != nil else { return }
                sampleHandler(buffer, captureTime)
            }
        }, "create IO proc")
        try Self.check(AudioDeviceStart(aggregate, procID), "start")
    }

    /// The audio process objects of DeskMelt's apps (the server, a client and its Dock proxies on this Mac) running now.
    private static func ownProcesses() -> [AudioObjectID] {
        var address = address(kAudioHardwarePropertyProcessObjectList)
        var size: UInt32 = 0
        let system = AudioObjectID(kAudioObjectSystemObject)
        guard AudioObjectGetPropertyDataSize(system, &address, 0, nil, &size) == noErr, size > 0 else { return [] }
        var processes = [AudioObjectID](repeating: 0, count: Int(size) / MemoryLayout<AudioObjectID>.size)
        guard AudioObjectGetPropertyData(system, &address, 0, nil, &size, &processes) == noErr else { return [] }
        return processes.filter { bundleID(of: $0)?.hasPrefix("com.dmng.deskmelt") == true }
    }

    private static func bundleID(of process: AudioObjectID) -> String? {
        var address = address(kAudioProcessPropertyBundleID)
        var value: Unmanaged<CFString>?
        var size = UInt32(MemoryLayout<Unmanaged<CFString>?>.size)
        guard AudioObjectGetPropertyData(process, &address, 0, nil, &size, &value) == noErr else { return nil }
        return value?.takeRetainedValue() as String?
    }

    private static func address(_ selector: AudioObjectPropertySelector) -> AudioObjectPropertyAddress {
        AudioObjectPropertyAddress(mSelector: selector, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
    }
}
