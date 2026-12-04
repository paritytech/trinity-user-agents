import Metal

/// Holds a texture without keeping it alive, for a cache that shares a texture only while something else holds it.
public final class WeakTexture {
    public private(set) weak var texture: MTLTexture?

    public init(_ texture: MTLTexture) {
        self.texture = texture
    }
}
