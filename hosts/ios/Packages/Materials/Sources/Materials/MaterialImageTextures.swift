import Foundation
import GPURendering
import Metal
import TrUAPIHost

private struct ImageTextureKey: Hashable {
    let source: ImageSource
    let channels: Int
}

extension MaterialImages {
    /// Uploads each distinct image once. Each layer gets the textures of its own image arguments, by argument index.
    /// A failed upload names the lowest layer that uses the image.
    func uploadedTextures(context: GPUContextProtocol) throws -> [Int: [UInt32: MTLTexture]] {
        var textures: [ImageTextureKey: MTLTexture] = [:]
        for (layer, layerImages) in sorted(by: { $0.key < $1.key }) {
            for image in layerImages.values {
                let key = ImageTextureKey(source: image.source, channels: image.channels)
                guard textures[key] == nil else { continue }
                do {
                    textures[key] = try context.texture(floatChannels: image.channels, from: image.image)
                } catch {
                    throw MaterialLayerFailure(layer: layer, cause: error)
                }
            }
        }
        return mapValues { layerImages in
            layerImages.compactMapValues { textures[ImageTextureKey(source: $0.source, channels: $0.channels)] }
        }
    }
}
