#import "DMAudioObjC.h"

BOOL DMAudioPlayerNodeTryPlay(AVAudioPlayerNode *node, NSString *_Nullable *_Nullable outReason) {
    @try {
        [node play];
        return YES;
    } @catch (NSException *exception) {
        if (outReason) { *outReason = exception.reason ?: exception.name; }
        return NO;
    }
}
