import Metal
@testable import GPURendering

/// Commands on one queue run in order, so an empty buffer committed after the conversion completes after it.
func waitForGPU(on context: GPUContextProtocol) async {
    guard let marker = context.queue(for: .materials).makeCommandBuffer() else { return }
    await withCheckedContinuation { continuation in
        marker.addCompletedHandler { _ in continuation.resume() }
        marker.commit()
    }
}

func readBytes(of texture: MTLTexture) -> [UInt8] {
    var bytes = [UInt8](repeating: 0, count: texture.width * texture.height * 4)
    texture.getBytes(
        &bytes,
        bytesPerRow: texture.width * 4,
        from: MTLRegionMake2D(0, 0, texture.width, texture.height),
        mipmapLevel: 0
    )
    return bytes
}
