import Foundation
import GPURendering
import Testing

@testable import Materials

/// A noise image is the costly part of a node's preparation, so a seed makes it once while the cache holds it. Nodes
/// and cards drawn with the same seed then share one texture, and the cache keeps only the few seeds in recent use.
@Suite("Material noise cache", .timeLimit(.minutes(2)))
struct MaterialNoiseCacheTests {
    @Test func concurrentRequestsForOneSeedGenerateOnceAndShareTheTexture() async throws {
        let generations = GenerationLog()
        let cache = try makeCache(generations)

        async let first = cache.texture(seed: 1)
        async let second = cache.texture(seed: 1)
        let textures = try await (first, second)

        #expect(textures.0 === textures.1)
        #expect(generations.count(of: 1) == 1)
    }

    @Test func aDifferentSeedGeneratesAgain() async throws {
        let generations = GenerationLog()
        let cache = try makeCache(generations)

        _ = try await cache.texture(seed: 1)
        _ = try await cache.texture(seed: 2)

        #expect(generations.count(of: 2) == 1)
    }

    @Test func theOldestSeedGeneratesAgainOnceFiveSeedsHaveBeenUsed() async throws {
        let generations = GenerationLog()
        let cache = try makeCache(generations)

        for seed: UInt32 in 1 ... 5 {
            _ = try await cache.texture(seed: seed)
        }
        _ = try await cache.texture(seed: 5)
        _ = try await cache.texture(seed: 1)

        #expect(generations.count(of: 5) == 1)
        #expect(generations.count(of: 1) == 2)
    }

    @Test func anEvictedSeedWhoseTextureIsStillHeldDoesNotGenerateAgain() async throws {
        let generations = GenerationLog()
        let cache = try makeCache(generations)

        let held = try await cache.texture(seed: 1)
        for seed: UInt32 in 2 ... 5 {
            _ = try await cache.texture(seed: seed)
        }
        let again = try await cache.texture(seed: 1)

        #expect(generations.count(of: 1) == 1)
        #expect(again === held)
    }

    @Test func aFailedUploadIsNotKeptSoTheNextRequestTriesAgain() async throws {
        let generations = GenerationLog()
        let gpuContext = try #require(GPUContext.shared)
        let uploads = UploadAttempts()
        let cache = MaterialNoiseCache(generate: generations.generate(seed:)) { bytes in
            guard uploads.next() > 1 else { throw UploadFailure() }
            return try gpuContext.texture(r8: bytes, width: 1, height: 1)
        }

        await #expect(throws: UploadFailure.self) { try await cache.texture(seed: 1) }
        _ = try await cache.texture(seed: 1)

        #expect(generations.count(of: 1) == 2)
    }
}

private struct UploadFailure: Error {}

/// Numbers upload attempts from 1. The cache uploads on a detached task, so the count is guarded by a lock.
private final class UploadAttempts: @unchecked Sendable {
    private let lock = NSLock()
    private var count = 0

    func next() -> Int {
        lock.withLock {
            count += 1
            return count
        }
    }
}

private func makeCache(_ generations: GenerationLog) throws -> MaterialNoiseCache {
    let gpuContext = try #require(GPUContext.shared)
    return MaterialNoiseCache(
        generate: generations.generate(seed:),
        upload: { bytes in try gpuContext.texture(r8: bytes, width: 1, height: 1) }
    )
}

/// Counts generations per seed. The cache generates on a detached task, so the count is guarded by a lock.
private final class GenerationLog: @unchecked Sendable {
    private let lock = NSLock()
    private var counts: [UInt32: Int] = [:]

    func generate(seed: UInt32) -> Data {
        lock.withLock { counts[seed, default: 0] += 1 }
        return Data([UInt8(truncatingIfNeeded: seed)])
    }

    func count(of seed: UInt32) -> Int {
        lock.withLock { counts[seed, default: 0] }
    }
}
