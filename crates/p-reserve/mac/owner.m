// The device owner's authentication for preserve (src/owner.rs): Touch ID or the login password, drawn by macOS.
// One question is one LAContext, never reused. Three calls: ask, wait for the answer, end (which takes the prompt off
// the screen if it is still there). The reply comes on a queue of LocalAuthentication's own: no run loop is needed.
//
// Built with ARC (build.rs). Written from the API as known; the build on a Mac is its first compilation.

#import <Foundation/Foundation.h>
#import <LocalAuthentication/LocalAuthentication.h>

@interface PreserveQuestion : NSObject
@property(nonatomic, strong) LAContext *context;
@property(nonatomic, strong) dispatch_semaphore_t answered;
@property(atomic) BOOL yes;
@property(atomic) long error;
@end

@implementation PreserveQuestion
@end

// A handle, or NULL where the reason is no UTF-8 or empty.
void *preserve_owner_ask(const char *reason) {
    @autoreleasepool {
        NSString *why = [NSString stringWithUTF8String:reason];
        if (why.length == 0) {
            return NULL;
        }
        PreserveQuestion *question = [PreserveQuestion new];
        question.context = [LAContext new];
        question.answered = dispatch_semaphore_create(0);
        [question.context evaluatePolicy:LAPolicyDeviceOwnerAuthentication
                         localizedReason:why
                                   reply:^(BOOL success, NSError *failure) {
                                       question.yes = success;
                                       question.error = (long)failure.code;
                                       dispatch_semaphore_signal(question.answered);
                                   }];
        return (__bridge_retained void *)question;
    }
}

// 1 yes, 0 no (with LocalAuthentication's error code), -1 no answer within `milliseconds`.
int preserve_owner_wait(void *handle, int64_t milliseconds, long *error) {
    PreserveQuestion *question = (__bridge PreserveQuestion *)handle;
    dispatch_time_t until = dispatch_time(DISPATCH_TIME_NOW, milliseconds * (int64_t)NSEC_PER_MSEC);
    if (dispatch_semaphore_wait(question.answered, until) != 0) {
        return -1;
    }
    // Stays answered for a later wait.
    dispatch_semaphore_signal(question.answered);
    *error = question.error;
    return question.yes ? 1 : 0;
}

void preserve_owner_end(void *handle) {
    @autoreleasepool {
        PreserveQuestion *question = (__bridge_transfer PreserveQuestion *)handle;
        [question.context invalidate];
    }
}
