@preconcurrency import AVFAudio
@preconcurrency import CoreMedia

extension AVAudioPCMBuffer {
    /// Copies the PCM samples of a captured audio sample buffer (ScreenCaptureKit delivers Float32, non-interleaved).
    public convenience init?(copying sampleBuffer: CMSampleBuffer) {
        guard let description = CMSampleBufferGetFormatDescription(sampleBuffer) else { return nil }
        let format = AVAudioFormat(cmAudioFormatDescription: description)
        let frames = CMSampleBufferGetNumSamples(sampleBuffer)
        guard frames > 0 else { return nil }
        self.init(pcmFormat: format, frameCapacity: AVAudioFrameCount(frames))
        frameLength = AVAudioFrameCount(frames)
        guard CMSampleBufferCopyPCMDataIntoAudioBufferList(sampleBuffer, at: 0, frameCount: Int32(frames),
                                                           into: mutableAudioBufferList) == noErr else { return nil }
    }
}
