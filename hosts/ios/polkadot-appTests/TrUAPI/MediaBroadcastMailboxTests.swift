import CoreMedia
import CoreVideo
import Foundation
import Testing
@testable import polkadot_app

final class MediaBroadcastMailboxTests {
    private let path = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString).path

    deinit { try? FileManager.default.removeItem(atPath: path) }

    @Test func frameCrossesTheMailboxUnchanged() throws {
        // Given
        let mailbox = try publishedMailbox()

        // When
        let frame = try #require(try mailbox.frame(after: 0, generation: 7))

        // Then
        CVPixelBufferLockBaseAddress(frame.buffer, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(frame.buffer, .readOnly) }
        let bytes = try #require(CVPixelBufferGetBaseAddress(frame.buffer))
        let lastRow = bytes.advanced(by: 31 * CVPixelBufferGetBytesPerRow(frame.buffer))
        #expect(lastRow.load(as: UInt8.self) == 0xAB)
    }

    /// Header words that do not match the frame, as an extension that dies between two writes leaves them.
    @Test(arguments: [(word: 8, value: Int64(2)), (word: 11, value: 33), (word: 11, value: -1), (word: 10, value: -1)])
    func headerThatDoesNotFitTheFrameIsRefused(word: Int, value: Int64) throws {
        // Given
        let mailbox = try publishedMailbox()
        let file = try FileHandle(forWritingTo: URL(fileURLWithPath: path))
        try file.seek(toOffset: UInt64(word * 8))
        try file.write(contentsOf: withUnsafeBytes(of: value) { Data($0) })
        try file.close()

        // Then
        #expect(throws: MediaBroadcastMailbox.Failure.self) {
            try mailbox.frame(after: 0, generation: 7)
        }
    }

    private func publishedMailbox() throws -> MediaBroadcastMailbox {
        let mailbox = try MediaBroadcastMailbox(path: path, create: true)
        try mailbox.prepare(generation: 7)
        _ = try mailbox.begin()
        var created: CVPixelBuffer?
        CVPixelBufferCreate(nil, 32, 32, kCVPixelFormatType_32BGRA, nil, &created)
        let buffer = try #require(created)
        CVPixelBufferLockBaseAddress(buffer, [])
        memset(CVPixelBufferGetBaseAddress(buffer), 0xAB, CVPixelBufferGetDataSize(buffer))
        CVPixelBufferUnlockBaseAddress(buffer, [])
        try mailbox.publish(buffer, time: CMTime(value: 1, timescale: 1), rotation: 0, generation: 7)
        return mailbox
    }
}
