#import "Private.h"

#import "Pending.h"

#import <dlfcn.h>
#import <objc/message.h>
#import <stdatomic.h>

const NSInteger E2EFailureDelivered = 2;
const NSInteger E2EFailureMissing = 3;

@interface XCPointerEventPath : NSObject
- (instancetype)initForTouchAtPoint:(CGPoint)point offset:(double)offset;
- (instancetype)initForTextInput;
- (instancetype)initForEventStream:(NSData *)stream frame:(CGRect)frame speed:(double)speed;
- (void)moveToPoint:(CGPoint)point atOffset:(double)offset;
- (void)liftUpAtOffset:(double)offset;
- (void)typeText:(NSString *)text atOffset:(double)offset typingSpeed:(NSUInteger)speed shouldRedact:(BOOL)redact;
- (void)typeKey:(NSString *)key modifiers:(NSUInteger)modifiers atOffset:(double)offset;
@end

@interface XCSynthesizedEventRecord : NSObject
- (instancetype)initWithName:(NSString *)name;
- (instancetype)initWithName:(NSString *)name interfaceOrientation:(NSInteger)orientation;
- (instancetype)initWithName:(NSString *)name displayID:(NSInteger)display interfaceOrientation:(NSInteger)orientation;
- (void)addPointerEventPath:(XCPointerEventPath *)path;
- (double)maximumOffset;
@end

@interface NSObject (E2E)
+ (id)deviceEventWithPage:(uint32_t)page usage:(uint32_t)usage duration:(double)duration;
- (BOOL)performDeviceEvent:(id)event error:(NSError **)error;
+ (id)elementWithProcessIdentifier:(pid_t)pid;
+ (id)axAttributesForElementSnapshotKeyPaths:(NSArray *)keyPaths isMacOS:(BOOL)mac;
- (id)accessibilityInterface;
- (id)eventSynthesizer;
- (id)synthesizeEvent:(id)record completion:(void (^)(BOOL sent, NSError *_Nullable error))completion;
+ (id)sharedSession;
- (id)daemonProxy;
- (id)_XCT_synthesizeEvent:(id)record implicitConfirmationInterval:(double)seconds completion:(void (^)(NSError *_Nullable failure))completion;
+ (id)eventStreamWithEventActions:(void (^)(id composer))actions;
- (void)touchDown:(CGPoint)point;
- (void)liftUp:(CGPoint)point;
- (void)advanceTime:(double)seconds;
- (NSData *)dataRepresentation;
- (void)notifyOnNextOccurrenceOfUserTestingEvent:(NSString *)event handler:(dispatch_block_t)handler;
- (NSDictionary *)defaultParameters;
- (id)requestSnapshotForElement:(id)element attributes:(NSArray *)attributes parameters:(NSDictionary *)parameters error:(NSError **)error;
- (double)AXTimeout;
- (BOOL)_setAXTimeout:(double)timeout error:(NSError **)error;
- (id)accessibilityElement;
- (void)requestElementAtPoint:(CGPoint)point reply:(void (^)(id _Nullable element, NSError *_Nullable error))reply;
- (NSArray *)activeForegroundApplications;
- (BOOL)hasKeyboardFocus;
- (uint64_t)traits;
- (instancetype)initWithUniformTypeIdentifier:(NSString *)type compressionQuality:(double)quality;
- (id)screenshotWithEncoding:(id)encoding options:(NSUInteger)options;
- (id)internalImage;
- (NSData *)data;
@end

static BOOL Has(Class class, NSArray<NSString *> *selectors) {
  for (NSString *name in selectors) {
    SEL selector = NSSelectorFromString(name);
    if (![class instancesRespondToSelector:selector] && ![class respondsToSelector:selector]) return NO;
  }
  return class != nil;
}

@implementation E2EPrivate

+ (NSSet<NSString *> *)capabilities {
  Class path = NSClassFromString(@"XCPointerEventPath"), record = NSClassFromString(@"XCSynthesizedEventRecord"), node = NSClassFromString(@"XCElementSnapshot");
  id client = Has(XCUIDevice.class, @[@"accessibilityInterface"]) ? [XCUIDevice.sharedDevice accessibilityInterface] : nil;
  id synthesizer = Has(XCUIDevice.class, @[@"eventSynthesizer"]) ? [XCUIDevice.sharedDevice eventSynthesizer] : nil;
  BOOL events = Has(record, @[@"initWithName:", @"initWithName:interfaceOrientation:", @"addPointerEventPath:", @"maximumOffset"]) && [synthesizer respondsToSelector:@selector(synthesizeEvent:completion:)];
  NSMutableSet *found = [NSMutableSet set];
  if (events && Has(path, @[@"initForTouchAtPoint:offset:", @"moveToPoint:atOffset:", @"liftUpAtOffset:"]) && Has(XCUIApplication.class, @[@"interfaceOrientation"])) [found addObject:@"touch"];
#if !TARGET_OS_SIMULATOR
  // Recap is what testmanagerd plays events with, and it composes the stream of several taps.
  dlopen("/System/Library/PrivateFrameworks/Recap.framework/Recap", RTLD_LAZY);
  if ([found containsObject:@"touch"] && Has(NSClassFromString(@"RCPSyntheticEventStream"), @[@"eventStreamWithEventActions:", @"touchDown:", @"liftUp:", @"advanceTime:", @"dataRepresentation"])
      && Has(path, @[@"initForEventStream:frame:speed:"]) && Has(record, @[@"initWithName:displayID:interfaceOrientation:"])
      && Has(NSClassFromString(@"XCTRunnerDaemonSession"), @[@"sharedSession", @"daemonProxy"])) [found addObject:@"taps"];
#endif
  if (events && Has(path, @[@"initForTextInput", @"typeText:atOffset:typingSpeed:shouldRedact:", @"typeKey:modifiers:atOffset:"])) [found addObject:@"text"];
  if (Has(NSClassFromString(@"XCDeviceEvent"), @[@"deviceEventWithPage:usage:duration:"]) && Has(XCUIDevice.class, @[@"performDeviceEvent:error:"])) [found addObject:@"key"];
  if ([client respondsToSelector:@selector(requestSnapshotForElement:attributes:parameters:error:)] && [client respondsToSelector:@selector(defaultParameters)]
      && Has(node, @[@"axAttributesForElementSnapshotKeyPaths:isMacOS:"]) && Has(NSClassFromString(@"XCAccessibilityElement"), @[@"elementWithProcessIdentifier:"])
      && Has(XCUIApplication.class, @[@"processID"])) [found addObject:@"snapshot"];
  if (Has(XCUIScreen.class, @[@"screenshotWithEncoding:options:"]) && Has(NSClassFromString(@"XCTImageEncoding"), @[@"initWithUniformTypeIdentifier:compressionQuality:"])
      && Has(XCUIScreenshot.class, @[@"internalImage"])) [found addObject:@"screenshot"];
  if ([found containsObject:@"snapshot"] && Has(NSClassFromString(@"XCTRunnerDaemonSession"), @[@"sharedSession", @"requestElementAtPoint:reply:"])
      && [client respondsToSelector:@selector(AXTimeout)] && [client respondsToSelector:@selector(_setAXTimeout:error:)]) [found addObject:@"hit"];
  if ([client respondsToSelector:@selector(activeForegroundApplications)] && Has(XCUIApplication.class, @[@"bundleID", @"processID"])) [found addObject:@"foreground"];
  return found;
}

+ (BOOL)catching:(NS_NOESCAPE dispatch_block_t)block error:(NSError **)error {
  NSError *raised = Raised(block);
  if (raised && error) *error = raised;
  return raised == nil;
}

/// Runs a private call that sends nothing itself, so an exception means only that this Xcode changed it.
static BOOL Reach(NS_NOESCAPE dispatch_block_t block, NSError **error) {
  NSError *raised = Raised(block);
  if (!raised) return YES;
  if (error) *error = Failed(E2EFailureMissing, raised.localizedDescription);
  return NO;
}

/// Sends an event. testmanagerd replies only once it has torn its virtual digitizer down, some 200 ms after the lift,
/// while the app itself reports `confirmation` a frame or two after it. With a confirmation this returns on whichever
/// comes first, and the reply is joined before the next event.
static BOOL Send(XCSynthesizedEventRecord *record, NSString *_Nullable confirmation, NSError **error) {
  __block double length = 0;
  if (!Reach(^{ length = [record maximumOffset]; }, error) || !Join(30, error)) return NO;
  void (^confirm)(dispatch_block_t) = ^(dispatch_block_t done) {
    [[XCUIDevice.sharedDevice accessibilityInterface] notifyOnNextOccurrenceOfUserTestingEvent:confirmation handler:done];
  };
  return Play(length + 10, confirmation ? confirm : nil, ^(E2EReply reply) {
    [[XCUIDevice.sharedDevice eventSynthesizer] synthesizeEvent:record completion:reply];
  }, error);
}

+ (BOOL)touch:(const E2EStroke *)strokes count:(NSInteger)count confirm:(BOOL)confirm error:(NSError **)error {
  __block XCSynthesizedEventRecord *record = nil;
  if (!Reach(^{
    record = [[NSClassFromString(@"XCSynthesizedEventRecord") alloc] initWithName:@"e2e touch" interfaceOrientation:UIInterfaceOrientationPortrait];
    for (NSInteger i = 0; i < count; i++) {
      E2EStroke stroke = strokes[i];
      XCPointerEventPath *path = [[NSClassFromString(@"XCPointerEventPath") alloc] initForTouchAtPoint:stroke.from offset:stroke.start];
      if (stroke.move > 0) {
        if (stroke.hold > 0) [path moveToPoint:stroke.from atOffset:stroke.start + stroke.hold];
        // testmanagerd walks from one point to the next in steps of 1/60 s, and rounds how many a stretch takes. A stretch
        // of one step can take none, and the last moves are lost in the lift. One of a few whole steps can lose one, and the
        // finger is then fast enough for iOS to throw a list further with every swipe. These take some four and a half. A
        // short move takes shorter ones: with two alone, a list that is pulled down does not refresh.
        NSInteger stretches = MAX((NSInteger)(stroke.move * 14), MIN(MAX((NSInteger)(stroke.move * 28), 2), 4));
        // UIKit goes by the last move it saw, so a finger that stands still before it lifts flings a list all the same. One
        // that slows creeps over its last 3 points instead, too slowly for a flick, in the time it has before it lifts.
        double length = hypot(stroke.to.x - stroke.from.x, stroke.to.y - stroke.from.y);
        double reach = stroke.slows && stroke.lift > stroke.hold + stroke.move && length > 3 ? 1 - 3 / length : 1;
        for (NSInteger stretch = 1; stretch <= stretches; stretch++) {
          double part = (double)stretch / stretches;
          // One speed for the first half of the time, and then slower down to a stop.
          double gone = (!stroke.slows ? part : part <= 0.5 ? part * 4 / 3 : 1 - (1 - part) * (1 - part) * 4 / 3) * reach;
          CGPoint at = CGPointMake(stroke.from.x + (stroke.to.x - stroke.from.x) * gone, stroke.from.y + (stroke.to.y - stroke.from.y) * gone);
          [path moveToPoint:at atOffset:stroke.start + stroke.hold + stroke.move * part];
        }
        if (reach < 1) [path moveToPoint:stroke.to atOffset:stroke.start + stroke.lift];
      }
      [path liftUpAtOffset:stroke.start + stroke.lift];
      [record addPointerEventPath:path];
    }
  }, error)) return NO;
  return Send(record, confirm ? @"TouchEventsCompleted" : nil, error);
}

+ (BOOL)taps:(NSInteger)count at:(CGPoint)point hold:(double)hold gap:(double)gap error:(NSError **)error {
  __block XCSynthesizedEventRecord *record = nil;
  __block id daemon = nil;
  if (!Reach(^{
    id stream = [NSClassFromString(@"RCPSyntheticEventStream") eventStreamWithEventActions:^(id composer) {
      for (NSInteger tap = 0; tap < count; tap++) {
        if (tap > 0) [composer advanceTime:gap];
        [composer touchDown:point];
        [composer advanceTime:hold];
        [composer liftUp:point];
      }
    }];
    XCPointerEventPath *path = [[NSClassFromString(@"XCPointerEventPath") alloc] initForEventStream:[stream dataRepresentation] frame:UIScreen.mainScreen.fixedCoordinateSpace.bounds speed:1];
    record = [[NSClassFromString(@"XCSynthesizedEventRecord") alloc] initWithName:@"e2e taps" displayID:0 interfaceOrientation:UIInterfaceOrientationPortrait];
    [record addPointerEventPath:path];
    daemon = [[NSClassFromString(@"XCTRunnerDaemonSession") sharedSession] daemonProxy];
  }, error) || !Join(30, error)) return NO;
  if (!record || !daemon) {
    if (error) *error = Failed(E2EFailureMissing, @"XCTest made no event of the taps");
    return NO;
  }
  // XCTest's own `synthesizeEvent:` refuses a stream for a daemon that it takes to be too old to place one on the screen.
  // The daemon of iOS 27 plays it where it was composed, which is where it belongs.
  __block BOOL handed = NO;
  __block atomic_bool replied = false;
  BOOL played = Play(count * (hold + gap) + 10, nil, ^(E2EReply reply) {
    [daemon _XCT_synthesizeEvent:record implicitConfirmationInterval:5 completion:^(NSError *failure) {
      atomic_store(&replied, true);
      reply(failure == nil, failure);
    }];
    handed = YES;
  }, error);
  // Only a stream that never went out can go as events instead. After one that the daemon refused, it turns every other
  // event down too, for seconds at least, as if the stream still played.
  if (!played && !handed && !atomic_load(&replied) && error) *error = Failed(E2EFailureMissing, @"testmanagerd took no stream of taps");
  return played;
}

static BOOL SendText(void (NS_NOESCAPE ^write)(XCPointerEventPath *), NSError **error) {
  __block XCSynthesizedEventRecord *record = nil;
  if (!Reach(^{
    XCPointerEventPath *path = [[NSClassFromString(@"XCPointerEventPath") alloc] initForTextInput];
    write(path);
    record = [[NSClassFromString(@"XCSynthesizedEventRecord") alloc] initWithName:@"e2e text"];
    [record addPointerEventPath:path];
  }, error)) return NO;
  return Send(record, nil, error);
}

+ (BOOL)type:(NSString *)text rate:(NSUInteger)rate error:(NSError **)error {
  return SendText(^(XCPointerEventPath *path) { [path typeText:text atOffset:0 typingSpeed:rate shouldRedact:YES]; }, error);
}

+ (BOOL)pressKey:(NSString *)key error:(NSError **)error {
  return SendText(^(XCPointerEventPath *path) { [path typeKey:key modifiers:0 atOffset:0]; }, error);
}

#if TARGET_OS_SIMULATOR
+ (void)detachHardwareKeyboard {
  void (*attach)(BOOL, uint8_t) = dlsym(RTLD_DEFAULT, "GSEventSetHardwareKeyboardAttached");
  if (attach) attach(NO, 0);
}
#endif

+ (BOOL)toggleKeyboard:(NSError **)error {
  // Keyboard Layout, on the consumer page of the HID usage tables.
  __block id event = nil;
  if (!Reach(^{ event = [NSClassFromString(@"XCDeviceEvent") deviceEventWithPage:0x0C usage:0x1AE duration:0.05]; }, error) || !Join(30, error)) return NO;
  __block BOOL sent = NO;
  __block NSError *refused = nil;
  NSError *raised = Raised(^{
    NSError *inner = nil;
    sent = [(id)XCUIDevice.sharedDevice performDeviceEvent:event error:&inner];
    refused = inner;
  });
  if (sent) return YES;
  if (error) *error = raised ?: Failed(E2EFailureDelivered, refused.localizedDescription ?: @"testmanagerd gave no reason");
  return NO;
}

+ (nullable id<XCUIElementSnapshot>)snapshot:(pid_t)pid maxDepth:(NSInteger)maxDepth behindModals:(BOOL)behindModals timeout:(NSTimeInterval)timeout error:(NSError **)error {
  // Never ask for `children`: XPC cannot decode that reply and drops it, and the call then hangs for a minute. The tree
  // comes without asking.
  static NSArray *attributes;
  __block id root = nil;
  __block NSError *failure = nil;
  if (!Reach(^{
    if (!attributes) {
      NSArray *keyPaths = @[@"elementType", @"identifier", @"label", @"value", @"placeholderValue", @"frame", @"enabled", @"selected", @"hasKeyboardFocus", @"traits"];
      id found = [NSClassFromString(@"XCElementSnapshot") axAttributesForElementSnapshotKeyPaths:keyPaths isMacOS:NO];
      attributes = [found isKindOfClass:NSSet.class] ? [found allObjects] : found;
    }
    id client = [XCUIDevice.sharedDevice accessibilityInterface];
    NSMutableDictionary *parameters = [NSMutableDictionary dictionaryWithDictionary:[client defaultParameters] ?: @{}];
    parameters[@"maxDepth"] = @(maxDepth);
    if (behindModals) parameters[@"snapshotKeyHonorModalViews"] = @NO;
    NSError *inner = nil;
    BOOL bounded = timeout > 0 && [client respondsToSelector:@selector(AXTimeout)] && [client respondsToSelector:@selector(_setAXTimeout:error:)];
    double usual = bounded ? [client AXTimeout] : 0;
    if (bounded) [client _setAXTimeout:timeout error:nil];
    id result = nil;
    @try {
      result = [client requestSnapshotForElement:[NSClassFromString(@"XCAccessibilityElement") elementWithProcessIdentifier:pid] attributes:attributes parameters:parameters error:&inner];
    } @finally {
      if (bounded) [client _setAXTimeout:usual error:nil];
    }
    failure = inner;
    root = [result valueForKey:@"_rootElementSnapshot"];
  }, error)) return nil;
  if (!root && error) *error = failure ?: Failed(1, @"the accessibility snapshot came back empty");
  return root;
}

+ (BOOL)finish:(NSError **)error {
  return Join(30, error);
}

+ (NSInteger)flagsOf:(id<XCUIElementSnapshot>)node {
  id object = node;
  NSInteger flags = 0;
  if ([object respondsToSelector:@selector(hasKeyboardFocus)] && [object hasKeyboardFocus]) flags |= 1;
  uint64_t traits = [object respondsToSelector:@selector(traits)] ? [object traits] : 0;
  if (traits & UIAccessibilityTraitHeader) flags |= 2;
  // 4 is taken: the snapshot marks a scroller that overflows with it.
  if (traits & UIAccessibilityTraitLink) flags |= 8;
  // The traits of a field that takes text, and of a text view: neither has a public name.
  if (traits & (1ULL << 18)) flags |= 16;
  if (traits & (1ULL << 47)) flags |= 32;
  return flags;
}

+ (nullable NSValue *)visiblePointOf:(id<XCUIElementSnapshot>)node before:(NSDate *)deadline timedOut:(BOOL *)timedOut {
  if (timedOut) *timedOut = NO;
  __block NSValue *point = nil;
  Reach(^{
    id object = node;
    if (![object respondsToSelector:@selector(accessibilityElement)]) return;
    id element = [object accessibilityElement];
    if (!element) return;
    NSTimeInterval remaining = deadline.timeIntervalSinceNow;
    if (remaining <= 0) {
      if (timedOut) *timedOut = YES;
      return;
    }
    Class sessionClass = NSClassFromString(@"XCTRunnerDaemonSession");
    SEL shared = NSSelectorFromString(@"sharedSession");
    SEL fetch = NSSelectorFromString(@"fetchAttributes:forElement:reply:");
    if (![sessionClass respondsToSelector:shared]) return;
    id session = ((id (*)(id, SEL))objc_msgSend)(sessionClass, shared);
    if (![session respondsToSelector:fetch]) return;
    NSString *key = @"XC_kAXXCAttributeVisiblePoint";
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    __block id value = nil;
    ((void (*)(id, SEL, id, id, void (^)(id, NSError *)))objc_msgSend)(session, fetch, @[key], element, ^(id reply, NSError *err) {
      (void)err;
      if ([reply isKindOfClass:NSDictionary.class]) value = reply[key];
      dispatch_semaphore_signal(done);
    });
    if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(remaining * NSEC_PER_SEC))) != 0) {
      if (timedOut) *timedOut = YES;
      return;
    }
    if ([value isKindOfClass:NSValue.class]) {
      point = value;
    } else if ([value isKindOfClass:NSDictionary.class]) {
      CGPoint decoded = CGPointZero;
      if (CGPointMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)value, &decoded)) {
        point = [NSValue valueWithCGPoint:decoded];
      }
    }
  }, nil);
  return point;
}

+ (NSArray *)elementsAt:(NSArray<NSValue *> *)points before:(NSDate *)deadline {
  static NSArray *attributes;
  // A finger is asked about at several points, and most of them are on one element, which is read once.
  NSMutableArray *elements = [NSMutableArray array], *nodes = [NSMutableArray array];
  Reach(^{
    if (!attributes) {
      id names = [NSClassFromString(@"XCElementSnapshot") axAttributesForElementSnapshotKeyPaths:@[@"elementType", @"identifier", @"label", @"frame"] isMacOS:NO];
      attributes = [names isKindOfClass:NSSet.class] ? [names allObjects] : names;
    }
    id client = [XCUIDevice.sharedDevice accessibilityInterface], session = [NSClassFromString(@"XCTRunnerDaemonSession") sharedSession];
    NSMutableDictionary *parameters = [NSMutableDictionary dictionaryWithDictionary:[client defaultParameters] ?: @{}];
    parameters[@"maxDepth"] = @1;
    double usual = [client AXTimeout];
    @try {
      for (NSValue *point in points) {
        NSTimeInterval remaining = deadline.timeIntervalSinceNow;
        if (remaining <= 0) return;
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        __block id element = nil;
        // The daemon answers a point that no element lies at with an error, "No AXElement found", so an error is no sign
        // that it could not ask, and is not read.
        [session requestElementAtPoint:point.CGPointValue reply:^(id reply, NSError *failure) {
          element = reply;
          dispatch_semaphore_signal(done);
        }];
        if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(remaining * NSEC_PER_SEC))) != 0) return;
        NSUInteger known = element ? [elements indexOfObject:element] : NSNotFound;
        id node = known == NSNotFound ? nil : nodes[known];
        if (element && !node) {
          remaining = deadline.timeIntervalSinceNow;
          if (remaining <= 0) return;
          // The read has no deadline of its own, so it gets the time that is left, and is not made when it cannot be given
          // one: a slow read would hold the runner for as long as accessibility takes.
          if ([client _setAXTimeout:remaining error:nil] && deadline.timeIntervalSinceNow > 0) {
            node = [[client requestSnapshotForElement:element attributes:attributes parameters:parameters error:nil] valueForKey:@"_rootElementSnapshot"];
          }
          // Something is at the point, and what it is could not be read. Written down as nothing there, it would read as
          // something that takes the touch.
          if (!node) node = @NO;
        }
        [elements addObject:element ?: NSNull.null];
        [nodes addObject:node ?: NSNull.null];
      }
    } @finally {
      [client _setAXTimeout:usual error:nil];
    }
  }, nil);
  // What was found by the time that ran out, or that a call failed, still holds.
  while (nodes.count < points.count) [nodes addObject:@NO];
  return nodes;
}

+ (NSArray<XCUIApplication *> *)foreground {
  __block NSArray *found = nil;
  Reach(^{ found = [[XCUIDevice.sharedDevice accessibilityInterface] activeForegroundApplications]; }, nil);
  return found ?: @[];
}

+ (nullable NSData *)screenshot:(NSString *)type quality:(double)quality error:(NSError **)error {
  __block NSData *data = nil;
  if (!Reach(^{
    id encoding = [[NSClassFromString(@"XCTImageEncoding") alloc] initWithUniformTypeIdentifier:type compressionQuality:quality];
    data = [[[(id)XCUIScreen.mainScreen screenshotWithEncoding:encoding options:0] internalImage] data];
  }, error)) return nil;
  if (!data && error) *error = Failed(1, @"the screen could not be captured");
  return data;
}

@end
