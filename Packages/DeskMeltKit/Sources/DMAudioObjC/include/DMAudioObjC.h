#import <AVFAudio/AVFAudio.h>

NS_ASSUME_NONNULL_BEGIN

/// Calls `-[AVAudioPlayerNode play]` and catches the Objective-C exception it raises when the engine does not render
/// ("player did not see an IO cycle"), which Swift cannot catch. Returns NO and the exception's reason in that case.
FOUNDATION_EXPORT BOOL DMAudioPlayerNodeTryPlay(AVAudioPlayerNode *node, NSString *_Nullable *_Nullable outReason);

NS_ASSUME_NONNULL_END
