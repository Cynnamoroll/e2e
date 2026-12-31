// The private XCTest surface the runner uses, all of it in one place. Classes are looked up by name when the runner
// starts, so an Xcode that dropped one costs that fast path and nothing else: `Device` has a public equivalent of each.
#import <UIKit/UIKit.h>
#import <XCTest/XCTest.h>

NS_ASSUME_NONNULL_BEGIN

@interface XCUIApplication (E2E)
- (pid_t)processID;
- (NSString *)bundleID;
- (NSInteger)interfaceOrientation;
@end

/// The code of an error raised after the event went out, so the device may have acted on it.
extern const NSInteger E2EFailureDelivered;
/// The code of an error that says this Xcode has no such private call. Nothing was sent.
extern const NSInteger E2EFailureMissing;

/// A finger that goes down at `from`, moves off after `hold` seconds, reaches `to` in `move` more, and lifts at `lift`. One
/// that `slows` comes to a stop there, so that a list it drags stays where it was dragged.
typedef struct {
  CGPoint from, to;
  double start, hold, move, lift;
  bool slows;
} E2EStroke;

@interface E2EPrivate : NSObject

/// Which private paths this Xcode has: `touch`, `taps`, `text`, `key`, `snapshot`, `screenshot`, `foreground`, `hit`.
+ (NSSet<NSString *> *)capabilities;

/// Runs `block`; an Objective-C exception from XCTest becomes an error, marked delivered since the call was under way.
+ (BOOL)catching:(NS_NOESCAPE dispatch_block_t)block error:(NSError **)error NS_SWIFT_NAME(catching(_:));

/// Plays strokes one after another, with no wait for the app to go idle. With `confirm` it returns once the app has
/// handled the touch, and otherwise once testmanagerd has torn the event down.
+ (BOOL)touch:(const E2EStroke *)strokes count:(NSInteger)count confirm:(BOOL)confirm error:(NSError **)error;

/// Taps `count` times at `point`: `hold` seconds down, and `gap` seconds up before the next. testmanagerd plays the
/// fingers of an ordinary event back to back, so one touches in the instant the last one lifts, and it answers an event
/// of one tap only 200 ms after the lift. This hands it one composed stream instead, which it plays with these times.
/// Fails with `E2EFailureMissing` only when no stream went out.
+ (BOOL)taps:(NSInteger)count at:(CGPoint)point hold:(double)hold gap:(double)gap error:(NSError **)error;

/// Types into whatever has the focus, `rate` characters a second. A backspace erases.
+ (BOOL)type:(NSString *)text rate:(NSUInteger)rate error:(NSError **)error;

/// Presses a key that is no character, such as Tab.
+ (BOOL)pressKey:(NSString *)key error:(NSError **)error;

#if TARGET_OS_SIMULATOR
/// Unplugs the keyboard that a simulator starts with. With it, a software keyboard that was hidden stays so for good.
+ (void)detachHardwareKeyboard;
#endif

/// Hides the software keyboard, or shows it, as the key for it on a hardware keyboard does.
+ (BOOL)toggleKeyboard:(NSError **)error;

/// One accessibility snapshot. The nodes conform to XCUIElementSnapshot. With `behindModals` it has also what a modal
/// view hides from VoiceOver, as a popover does with the screen around it. An app that iOS stops while it is asked never
/// answers, and `timeout` is how many seconds it is waited for then: 0 for as long as XCTest waits.
+ (nullable id<XCUIElementSnapshot>)snapshot:(pid_t)pid maxDepth:(NSInteger)maxDepth behindModals:(BOOL)behindModals timeout:(NSTimeInterval)timeout error:(NSError **)error;

/// Waits until testmanagerd has answered for the event before, which is when it takes the next one. What is read after
/// this is what that next event finds.
+ (BOOL)finish:(NSError **)error;

/// What XCUIElementSnapshot leaves out: 1 has the keyboard focus, 2 is a heading, 8 is a link, 16 takes text, 32 is a
/// text view.
+ (NSInteger)flagsOf:(id<XCUIElementSnapshot>)node;

/// The point UIKit's hit test finds the element visible at before `deadline`, when accessibility reports one.
/// Sets `timedOut` if the accessibility server did not reply in time.
+ (nullable NSValue *)visiblePointOf:(id<XCUIElementSnapshot>)node before:(NSDate *)deadline timedOut:(BOOL *)timedOut;

/// What accessibility finds at each of `points` of the screen, as VoiceOver does for a finger there: the element, read
/// alone, `NSNull` where there is none, or `@NO` where the accessibility server did not answer by `deadline`, or where an
/// element that it found could not be read.
+ (NSArray *)elementsAt:(NSArray<NSValue *> *)points before:(NSDate *)deadline;

/// The apps in front, the topmost first. A system alert makes SpringBoard the one.
+ (NSArray<XCUIApplication *> *)foreground;

/// The screen as testmanagerd encodes it: `public.png` or `public.jpeg`. Its pixels are always portrait.
+ (nullable NSData *)screenshot:(NSString *)type quality:(double)quality error:(NSError **)error;

@end

NS_ASSUME_NONNULL_END
