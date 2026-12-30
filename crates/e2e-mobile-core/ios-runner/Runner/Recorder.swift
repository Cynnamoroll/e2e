import AVFoundation
import UIKit

/// Where the fingers of the gestures the runner sent are, for a recording that shows them.
final class Fingers: @unchecked Sendable {
  /// How long a mark stays after the finger lifted. A tap alone is shorter than a frame.
  private static let linger = 0.15

  private let lock = NSLock()
  private var nextId: UInt64 = 0
  private var gestures: [(id: UInt64, sent: TimeInterval, strokes: [E2EStroke])] = []

  /// Remembers strokes that go out now, with their points on the display as it is built.
  @discardableResult
  func sent(_ strokes: [E2EStroke]) -> UInt64 {
    let now = ProcessInfo.processInfo.systemUptime
    return lock.withLock {
      gestures.removeAll { gesture in gesture.strokes.allSatisfy { now - gesture.sent > $0.start + $0.lift + Self.linger } }
      nextId &+= 1
      let id = nextId
      gestures.append((id, now, strokes))
      return id
    }
  }

  /// Drops strokes that never went out, so a fallback does not draw them twice.
  func drop(_ id: UInt64) {
    lock.withLock { gestures.removeAll { $0.id == id } }
  }

  /// The points that fingers touch at `uptime`.
  func down(at uptime: TimeInterval) -> [CGPoint] {
    lock.withLock {
      gestures.flatMap { gesture in gesture.strokes.compactMap { Self.place(of: $0, after: uptime - gesture.sent) } }
    }
  }

  /// Where a stroke's finger is `seconds` after its gesture went out, and `nil` while it is up.
  static func place(of stroke: E2EStroke, after seconds: TimeInterval) -> CGPoint? {
    let since = seconds - stroke.start
    guard since >= 0, since <= stroke.lift + linger else { return nil }
    let moved = stroke.move > 0 ? min(max((since - stroke.hold) / stroke.move, 0), 1) : 0
    return CGPoint(x: stroke.from.x + (stroke.to.x - stroke.from.x) * moved, y: stroke.from.y + (stroke.to.y - stroke.from.y) * moved)
  }
}

/// Records the screen into an MP4 in the runner's own folder, which the client reads piece by piece once it is finished.
/// A frame is a screenshot, so a second has as many as testmanagerd hands out, and never more than `rate`.
final class Recorder: @unchecked Sendable {
  /// The most frames a second.
  private static let rate = 12.0
  /// A recording that nobody stops ends by itself, so a client that vanished does not fill the phone.
  private static let longest: TimeInterval = 30 * 60
  /// The radius of the mark that shows a finger, in points.
  private static let mark = 14.0

  static var file: URL { URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("e2e-recording.mp4") }

  struct Finished {
    let seconds: TimeInterval
    let bytes: Int
  }

  private let writer: AVAssetWriter
  private let input: AVAssetWriterInput
  private let adaptor: AVAssetWriterInputPixelBufferAdaptor
  private let size: CGSize
  /// Pixels of a point.
  private let scale: CGFloat
  private let fingers: Fingers?
  private let began = ProcessInfo.processInfo.systemUptime
  private let lock = NSLock()
  private var stopping = false
  private var last: TimeInterval = 0
  private var failure: Failure?
  private var finished: Finished?
  private let ended = DispatchSemaphore(value: 0)

  /// Starts to record with `first`, and goes on with what `frame` answers on a thread of its own.
  init(first: CGImage, turned: UIImage.Orientation, fingers: Fingers?, frame: @escaping @Sendable () -> CGImage?) throws {
    // H.264 has no odd sizes.
    size = CGSize(width: first.width & ~1, height: first.height & ~1)
    scale = CGFloat(first.width) / max(UIScreen.main.fixedCoordinateSpace.bounds.width, 1)
    self.fingers = fingers
    try? FileManager.default.removeItem(at: Self.file)
    do { writer = try AVAssetWriter(outputURL: Self.file, fileType: .mp4) } catch { throw Failure("the video file could not be opened: \(error.localizedDescription)") }
    let compression: [String: Any] = [AVVideoAverageBitRateKey: 4_000_000, AVVideoExpectedSourceFrameRateKey: Self.rate]
    let settings: [String: Any] = [
      AVVideoCodecKey: AVVideoCodecType.h264, AVVideoWidthKey: Int(size.width), AVVideoHeightKey: Int(size.height),
      AVVideoCompressionPropertiesKey: compression,
    ]
    input = AVAssetWriterInput(mediaType: .video, outputSettings: settings)
    input.expectsMediaDataInRealTime = true
    input.transform = Self.upright(turned, size)
    let pixels: [String: Any] = [
      kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA,
      kCVPixelBufferWidthKey as String: Int(size.width), kCVPixelBufferHeightKey as String: Int(size.height),
    ]
    adaptor = AVAssetWriterInputPixelBufferAdaptor(assetWriterInput: input, sourcePixelBufferAttributes: pixels)
    guard writer.canAdd(input) else { throw Failure("this device cannot encode a recording of its screen") }
    writer.add(input)
    guard writer.startWriting() else { throw Failure("the recording could not start: \(writer.error?.localizedDescription ?? "no reason given")") }
    writer.startSession(atSourceTime: .zero)
    guard add(first, at: 0) else { throw Failure("the recording took no frame: \(writer.error?.localizedDescription ?? "no reason given")") }
    Thread.detachNewThread { [self] in
      record(frame)
      ended.signal()
    }
  }

  private func record(_ frame: () -> CGImage?) {
    while !lock.withLock({ stopping }) {
      let taken = ProcessInfo.processInfo.systemUptime
      if taken - began > Self.longest { break }
      autoreleasepool {
        // A frame that could not be taken or encoded is left out, and the one before it stays on the screen.
        if let image = frame(), input.isReadyForMoreMediaData { _ = add(image, at: ProcessInfo.processInfo.systemUptime - began) }
      }
      if writer.status == .failed {
        lock.withLock { failure = Failure("the recording failed: \(writer.error?.localizedDescription ?? "no reason given")", delivered: true) }
        break
      }
      let rest = 1 / Self.rate - (ProcessInfo.processInfo.systemUptime - taken)
      if rest > 0 { Thread.sleep(forTimeInterval: rest) }
    }
  }

  private func add(_ image: CGImage, at seconds: TimeInterval) -> Bool {
    guard let pool = adaptor.pixelBufferPool else { return false }
    var made: CVPixelBuffer?
    guard CVPixelBufferPoolCreatePixelBuffer(nil, pool, &made) == kCVReturnSuccess, let buffer = made else { return false }
    CVPixelBufferLockBaseAddress(buffer, [])
    let drawn = draw(image, into: buffer, marks: fingers?.down(at: began + seconds) ?? [])
    CVPixelBufferUnlockBaseAddress(buffer, [])
    // Two frames never share a time, which the writer refuses.
    let at = max(seconds, last + 0.001)
    guard drawn, adaptor.append(buffer, withPresentationTime: CMTime(seconds: at, preferredTimescale: 600)) else { return false }
    last = at
    return true
  }

  private func draw(_ image: CGImage, into buffer: CVPixelBuffer, marks: [CGPoint]) -> Bool {
    let info = CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue
    guard let context = CGContext(
      data: CVPixelBufferGetBaseAddress(buffer), width: CVPixelBufferGetWidth(buffer), height: CVPixelBufferGetHeight(buffer), bitsPerComponent: 8,
      bytesPerRow: CVPixelBufferGetBytesPerRow(buffer), space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: info
    ) else { return false }
    // The screen may have changed its size since the recording started; the picture keeps its own.
    context.draw(image, in: CGRect(x: 0, y: size.height - CGFloat(image.height), width: CGFloat(image.width), height: CGFloat(image.height)))
    let radius = Self.mark * scale
    for point in marks {
      // A half transparent disc with a light rim, which shows on any background. The context counts from the bottom.
      let disc = CGRect(x: point.x * scale - radius, y: size.height - point.y * scale - radius, width: radius * 2, height: radius * 2)
      context.setFillColor(gray: 0.35, alpha: 0.5)
      context.fillEllipse(in: disc)
      context.setStrokeColor(gray: 1, alpha: 0.8)
      context.setLineWidth(radius * 0.15)
      context.strokeEllipse(in: disc.insetBy(dx: radius * 0.075, dy: radius * 0.075))
    }
    return true
  }

  /// Turns the picture of the display as it is built the way the user sees it.
  private static func upright(_ turned: UIImage.Orientation, _ size: CGSize) -> CGAffineTransform {
    switch turned {
    case .down, .downMirrored: return CGAffineTransform(a: -1, b: 0, c: 0, d: -1, tx: size.width, ty: size.height)
    case .left, .leftMirrored: return CGAffineTransform(a: 0, b: -1, c: 1, d: 0, tx: 0, ty: size.width)
    case .right, .rightMirrored: return CGAffineTransform(a: 0, b: 1, c: -1, d: 0, tx: size.height, ty: 0)
    default: return .identity
    }
  }

  /// Ends the recording, and answers once its file is complete. Asked again, it answers the same.
  func stop() throws -> Finished {
    if let finished { return finished }
    lock.withLock { stopping = true }
    // The thread is inside one screenshot at most.
    guard Self.wait(for: ended, seconds: 20) else { throw Failure("the recording did not stop", delivered: true) }
    let seconds = max(min(ProcessInfo.processInfo.systemUptime - began, Self.longest), last)
    input.markAsFinished()
    writer.endSession(atSourceTime: CMTime(seconds: seconds, preferredTimescale: 600))
    let written = DispatchSemaphore(value: 0)
    writer.finishWriting { written.signal() }
    guard Self.wait(for: written, seconds: 20) else { throw Failure("the video file was not finished in time", delivered: true) }
    if let failure = lock.withLock({ failure }) { throw failure }
    guard writer.status == .completed else {
      throw Failure("the video file could not be finished: \(writer.error?.localizedDescription ?? "no reason given")", delivered: true)
    }
    let bytes = (try? FileManager.default.attributesOfItem(atPath: Self.file.path)[.size] as? NSNumber)?.intValue ?? 0
    let done = Finished(seconds: seconds, bytes: bytes)
    finished = done
    return done
  }

  /// Ends a recording that nobody wants any more, and removes its file.
  func discard() {
    lock.withLock { stopping = true }
    if finished == nil, Self.wait(for: ended, seconds: 20) { writer.cancelWriting() }
    try? FileManager.default.removeItem(at: Self.file)
  }

  /// Waits for something another thread ends, and leaves it ended for whoever asks next. The run loop turns meanwhile,
  /// since XCTest may hand that thread its answer on this one.
  private static func wait(for semaphore: DispatchSemaphore, seconds: TimeInterval) -> Bool {
    let limit = Date(timeIntervalSinceNow: seconds)
    while semaphore.wait(timeout: .now()) != .success {
      if limit.timeIntervalSinceNow <= 0 { return false }
      RunLoop.current.run(mode: .default, before: Date(timeIntervalSinceNow: 0.005))
    }
    semaphore.signal()
    return true
  }

  /// A part of the finished file.
  static func read(from offset: Int, most: Int) throws -> Data {
    guard let file = try? FileHandle(forReadingFrom: Self.file) else { throw Failure("there is no finished recording to read") }
    defer { try? file.close() }
    do {
      try file.seek(toOffset: UInt64(max(offset, 0)))
      return try file.read(upToCount: max(most, 0)) ?? Data()
    } catch { throw Failure("the recording could not be read: \(error.localizedDescription)") }
  }
}
