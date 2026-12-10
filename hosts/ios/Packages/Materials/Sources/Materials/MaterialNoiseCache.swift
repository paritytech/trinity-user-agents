import Foundation
import FoundationExt
import GPURendering
import Metal
import TrUAPIHost

/// The noise texture of each recently used seed. Every node and card drawn with a seed shares one texture, and the
/// generation runs off the caller's executor.
public actor MaterialNoiseCache {
    typealias Generate = @Sendable (UInt32) -> Data
    typealias Upload = @Sendable (Data) throws -> MTLTexture

    private static let capacity = 4

    private let generate: Generate
    private let upload: Upload
    private var textures: [UInt32: Task<MTLTexture, Error>] = [:]
    /// Least recently used first.
    private var recentSeeds: [UInt32] = []
    /// Held weakly, so a texture evicted from `textures` is reused for as long as a caller still holds it.
    private var weakTextures: [UInt32: WeakBox<MTLTexture>] = [:]

    init(generate: @escaping Generate = { materialNoise(seed: $0) }, upload: @escaping Upload) {
        self.generate = generate
        self.upload = upload
    }

    func texture(seed: UInt32) async throws -> MTLTexture {
        if let existing = textures[seed] {
            markUsed(seed)
            return try await existing.value
        }
        removeReleasedTextures()
        if let held = weakTextures[seed]?.value {
            keep(seed, Task<MTLTexture, Error> { held })
            return held
        }
        let generate = generate
        let upload = upload
        let task = Task.detached { try upload(generate(seed)) }
        keep(seed, task)
        do {
            let texture = try await task.value
            weakTextures[seed] = WeakBox(texture)
            return texture
        } catch {
            forget(seed, ifStill: task)
            throw error
        }
    }
}

extension MaterialNoiseCache {
    /// The one cache the app shares. Nil on a device without a Metal GPU.
    public static let shared: MaterialNoiseCache? = GPUContext.shared.map { gpuContext in
        MaterialNoiseCache { bytes in
            try gpuContext.texture(r8: bytes, width: noiseSide, height: noiseSide)
        }
    }

    private static let noiseSide = 1_024
}

private extension MaterialNoiseCache {
    func markUsed(_ seed: UInt32) {
        recentSeeds.removeAll { $0 == seed }
        recentSeeds.append(seed)
    }

    func keep(_ seed: UInt32, _ task: Task<MTLTexture, Error>) {
        textures[seed] = task
        recentSeeds.append(seed)
        evictOldest()
    }

    func removeReleasedTextures() {
        weakTextures = weakTextures.filter { $0.value.value != nil }
    }

    /// A failed texture is not kept, so the next request for its seed tries again. The seed may meanwhile have been
    /// evicted and requested anew, and that newer task stays.
    func forget(_ seed: UInt32, ifStill task: Task<MTLTexture, Error>) {
        guard textures[seed] == task else { return }
        textures[seed] = nil
        recentSeeds.removeAll { $0 == seed }
    }

    func evictOldest() {
        while recentSeeds.count > Self.capacity {
            textures[recentSeeds.removeFirst()] = nil
        }
    }
}
