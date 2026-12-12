#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <dispatch/dispatch.h>
#import <dlfcn.h>

typedef struct {
    double x, y, width, height;
    uint16_t pixels_wide, pixels_high;
} RCRDisplay;

API_AVAILABLE(macos(12.3))
@interface RCRCapture : NSObject <SCStreamOutput, SCStreamDelegate> {
@public
    NSCondition *condition;
    SCStream *stream;
    CVPixelBufferRef latest;
    NSString *statusKey;
    CGDirectDisplayID displayID;
    CGRect bounds;
    BOOL stopped;
}
@end

@implementation RCRCapture
- (void)dealloc {
    if (latest) CVPixelBufferRelease(latest);
}

- (void)stream:(SCStream *)sender didStopWithError:(NSError *)error {
    [condition lock];
    stopped = YES;
    [condition signal];
    [condition unlock];
}

- (void)stream:(SCStream *)sender
    didOutputSampleBuffer:(CMSampleBufferRef)sample
    ofType:(SCStreamOutputType)type {
    if (type != SCStreamOutputTypeScreen || !CMSampleBufferIsValid(sample)) return;
    NSArray *attachments = (__bridge NSArray *)CMSampleBufferGetSampleAttachmentsArray(sample, false);
    NSDictionary *metadata = attachments.firstObject;
    NSNumber *status = metadata[statusKey];
    if (!status || status.integerValue != SCFrameStatusComplete) return;
    CVPixelBufferRef buffer = CMSampleBufferGetImageBuffer(sample);
    if (!buffer || CVPixelBufferGetPixelFormatType(buffer) != kCVPixelFormatType_32BGRA) return;

    [condition lock];
    if (!stopped) {
        if (latest) CVPixelBufferRelease(latest);
        latest = CVPixelBufferRetain(buffer);
        [condition signal];
    }
    [condition unlock];
}
@end

bool rcr_macos_capture_available(void) {
    if (@available(macOS 12.3, *)) return true;
    return false;
}

int rcr_macos_host_permissions(bool request) {
    if (!rcr_macos_capture_available()) return 1;
    if (!CGPreflightScreenCaptureAccess()) {
        if (!request || !CGRequestScreenCaptureAccess()) return 2;
    }
    if (!CGPreflightPostEventAccess()) {
        if (!request || !CGRequestPostEventAccess()) return 3;
    }
    return 0;
}

void rcr_macos_privacy_settings(bool input) {
    @autoreleasepool {
        NSString *pane = input ? @"Privacy_Accessibility" : @"Privacy_ScreenCapture";
        NSString *url = [@"x-apple.systempreferences:com.apple.preference.security?" stringByAppendingString:pane];
        [[NSWorkspace sharedWorkspace] openURL:[NSURL URLWithString:url]];
    }
}

void *rcr_macos_capture_start(RCRDisplay *display, uint16_t maxWidth, uint16_t maxHeight,
                              uint32_t maxFps) {
    @autoreleasepool {
        if (@available(macOS 12.3, *)) {
            // Keep the existing controller launchable on macOS 12.0–12.2.
            static void *framework;
            static dispatch_once_t load;
            dispatch_once(&load, ^{
                framework = dlopen("/System/Library/Frameworks/ScreenCaptureKit.framework/ScreenCaptureKit",
                                   RTLD_LAZY | RTLD_LOCAL);
            });
            if (!framework) return NULL;
            NSString *__unsafe_unretained *key = (NSString *__unsafe_unretained *)dlsym(framework, "SCStreamFrameInfoStatus");
            if (!key || !*key) return NULL;

            dispatch_semaphore_t enumerated = dispatch_semaphore_create(0);
            __block SCShareableContent *content;
            Class contentClass = NSClassFromString(@"SCShareableContent");
            [contentClass getShareableContentExcludingDesktopWindows:NO onScreenWindowsOnly:YES
                completionHandler:^(SCShareableContent *value, __unused NSError *error) {
                    content = value;
                    dispatch_semaphore_signal(enumerated);
                }];
            if (dispatch_semaphore_wait(enumerated, dispatch_time(DISPATCH_TIME_NOW, 4 * NSEC_PER_SEC))) {
                return NULL;
            }

            CGDirectDisplayID displayID = CGMainDisplayID();
            SCDisplay *mainDisplay = nil;
            for (SCDisplay *candidate in content.displays) {
                if (candidate.displayID == displayID) {
                    mainDisplay = candidate;
                    break;
                }
            }
            if (!mainDisplay) return NULL;
            CGRect bounds = CGDisplayBounds(displayID);
            if (CGRectIsEmpty(bounds)) return NULL;
            // Capture backing pixels on Retina displays. Pointer coordinates
            // still map to the logical bounds reported by Core Graphics.
            CGDisplayModeRef mode = CGDisplayCopyDisplayMode(displayID);
            size_t pixelWidth = mode ? CGDisplayModeGetPixelWidth(mode) : mainDisplay.width;
            size_t pixelHeight = mode ? CGDisplayModeGetPixelHeight(mode) : mainDisplay.height;
            if (mode) CGDisplayModeRelease(mode);
            if (pixelWidth < 2 || pixelHeight < 2) return NULL;
            double scale = fmin(1.0, fmin((double)maxWidth / pixelWidth, (double)maxHeight / pixelHeight));
            uint16_t width = MAX(2, (uint16_t)floor(pixelWidth * scale));
            uint16_t height = MAX(2, (uint16_t)floor(pixelHeight * scale));

            RCRCapture *capture = [RCRCapture new];
            capture->condition = [NSCondition new];
            capture->displayID = displayID;
            capture->bounds = bounds;
            capture->statusKey = *key;
            Class filterClass = NSClassFromString(@"SCContentFilter");
            SCContentFilter *filter = [[filterClass alloc] initWithDisplay:mainDisplay excludingWindows:@[]];
            Class configClass = NSClassFromString(@"SCStreamConfiguration");
            SCStreamConfiguration *config = [configClass new];
            config.width = width;
            config.height = height;
            config.pixelFormat = kCVPixelFormatType_32BGRA;
            config.minimumFrameInterval = CMTimeMake(1, (int32_t)maxFps);
            config.queueDepth = 3;
            config.showsCursor = YES;
            Class streamClass = NSClassFromString(@"SCStream");
            capture->stream = [[streamClass alloc] initWithFilter:filter configuration:config delegate:capture];
            dispatch_queue_t delivery = dispatch_queue_create("com.computerization.rcremote.capture", DISPATCH_QUEUE_SERIAL);
            if (![capture->stream addStreamOutput:capture type:SCStreamOutputTypeScreen
                              sampleHandlerQueue:delivery error:nil]) return NULL;

            dispatch_semaphore_t started = dispatch_semaphore_create(0);
            __block BOOL ready = NO;
            [capture->stream startCaptureWithCompletionHandler:^(NSError *error) {
                [capture->condition lock];
                ready = error == nil && !capture->stopped;
                BOOL timedOut = capture->stopped;
                dispatch_semaphore_signal(started);
                [capture->condition unlock];
                if (timedOut && !error) [capture->stream stopCaptureWithCompletionHandler:nil];
            }];
            const BOOL signalled = dispatch_semaphore_wait(started, dispatch_time(DISPATCH_TIME_NOW, 4 * NSEC_PER_SEC)) == 0;
            [capture->condition lock];
            BOOL usable = signalled && ready;
            BOOL alreadyStarted = ready;
            if (!usable) capture->stopped = YES;
            [capture->condition unlock];
            if (!usable) {
                if (alreadyStarted) [capture->stream stopCaptureWithCompletionHandler:nil];
                [capture->stream removeStreamOutput:capture type:SCStreamOutputTypeScreen error:nil];
                return NULL;
            }

            *display = (RCRDisplay){bounds.origin.x, bounds.origin.y, bounds.size.width,
                                    bounds.size.height, width, height};
            return (__bridge_retained void *)capture;
        }
        return NULL;
    }
}

int rcr_macos_capture_read(void *handle, uint8_t *pixels, size_t width, size_t height) {
    @autoreleasepool {
        if (@available(macOS 12.3, *)) {
            RCRCapture *capture = (__bridge RCRCapture *)handle;
            if (!CGPreflightScreenCaptureAccess() || !CGPreflightPostEventAccess() ||
                capture->displayID != CGMainDisplayID() ||
                !CGRectEqualToRect(capture->bounds, CGDisplayBounds(capture->displayID))) return -1;

            [capture->condition lock];
            if (!capture->latest && !capture->stopped) {
                [capture->condition waitUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.1]];
            }
            CVPixelBufferRef buffer = capture->latest;
            capture->latest = NULL;
            BOOL stopped = capture->stopped;
            [capture->condition unlock];

            int result = stopped ? -1 : 0;
            if (buffer) {
                if (!stopped && CVPixelBufferGetWidth(buffer) == width &&
                    CVPixelBufferGetHeight(buffer) == height &&
                    CVPixelBufferLockBaseAddress(buffer, kCVPixelBufferLock_ReadOnly) == kCVReturnSuccess) {
                    const uint8_t *source = CVPixelBufferGetBaseAddress(buffer);
                    size_t stride = CVPixelBufferGetBytesPerRow(buffer);
                    if (source && stride >= width * 4) {
                        size_t rowBytes = width * 4;
                        if (stride == rowBytes) {
                            memcpy(pixels, source, rowBytes * height);
                        } else {
                            for (size_t row = 0; row < height; row++) {
                                memcpy(pixels + row * rowBytes, source + row * stride, rowBytes);
                            }
                        }
                        result = 1;
                    }
                    CVPixelBufferUnlockBaseAddress(buffer, kCVPixelBufferLock_ReadOnly);
                }
                CVPixelBufferRelease(buffer);
            }
            return result;
        }
        return -1;
    }
}

void rcr_macos_capture_stop(void *handle) {
    @autoreleasepool {
        if (@available(macOS 12.3, *)) {
            RCRCapture *capture = (__bridge_transfer RCRCapture *)handle;
            [capture->condition lock];
            capture->stopped = YES;
            [capture->condition unlock];
            [capture->stream stopCaptureWithCompletionHandler:nil];
            [capture->stream removeStreamOutput:capture type:SCStreamOutputTypeScreen error:nil];
        }
    }
}

static void post(CGEventRef event, uint8_t modifiers) {
    if (!event) return;
    CGEventFlags flags = 0;
    if (modifiers & 1) flags |= kCGEventFlagMaskShift;
    if (modifiers & 2) flags |= kCGEventFlagMaskControl;
    if (modifiers & 4) flags |= kCGEventFlagMaskAlternate;
    if (modifiers & 8) flags |= kCGEventFlagMaskCommand;
    CGEventSetFlags(event, flags);
    CGEventPost(kCGHIDEventTap, event);
    CFRelease(event);
}

void rcr_macos_key(uint16_t key, bool down, bool repeat, uint8_t modifiers) {
    CGEventRef event = CGEventCreateKeyboardEvent(NULL, key, down);
    if (!event) return;
    if (key >= 0x36 && key <= 0x3e && key != 0x39) {
        CGEventSetType(event, kCGEventFlagsChanged);
    }
    if (repeat) CGEventSetIntegerValueField(event, kCGKeyboardEventAutorepeat, 1);
    post(event, modifiers);
}

void rcr_macos_text(const uint16_t *text, size_t length) {
    for (int down = 1; down >= 0; down--) {
        CGEventRef event = CGEventCreateKeyboardEvent(NULL, 0, down != 0);
        if (!event) continue;
        CGEventKeyboardSetUnicodeString(event, length, text);
        post(event, 0);
    }
}

void rcr_macos_mouse(double x, double y, uint8_t button, uint8_t action,
                    uint8_t clicks, uint8_t modifiers) {
    static const CGEventType left[] = {kCGEventLeftMouseDown, kCGEventLeftMouseUp, kCGEventLeftMouseDragged};
    static const CGEventType right[] = {kCGEventRightMouseDown, kCGEventRightMouseUp, kCGEventRightMouseDragged};
    static const CGEventType other[] = {kCGEventOtherMouseDown, kCGEventOtherMouseUp, kCGEventOtherMouseDragged};
    const CGEventType *events = button == 0 ? left : button == 1 ? right : other;
    CGEventType type = action == 3 ? kCGEventMouseMoved : events[action];
    CGEventRef event = CGEventCreateMouseEvent(NULL, type, CGPointMake(x, y), button);
    if (event && action != 3) CGEventSetIntegerValueField(event, kCGMouseEventClickState, clicks);
    post(event, modifiers);
}

void rcr_macos_scroll(int16_t amount, bool horizontal, uint8_t modifiers) {
    // The desktop protocol expresses 120 units per line and also sends high-resolution deltas.
    int32_t pixels = (int32_t)round(amount / 3.0);
    if (!pixels && amount) pixels = amount > 0 ? 1 : -1;
    if (horizontal) pixels = -pixels;
    CGEventRef event = CGEventCreateScrollWheelEvent(NULL, kCGScrollEventUnitPixel, 2,
                                                     horizontal ? 0 : pixels, horizontal ? pixels : 0);
    post(event, modifiers);
}

double rcr_macos_double_click_interval(void) {
    return [NSEvent doubleClickInterval];
}
