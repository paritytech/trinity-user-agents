import simd
import TrUAPIHost

/// The per-frame values the uniform roles read.
struct MaterialFrameInputs: Equatable {
    let time: Float
    /// Roll over 90 and pitch over 90.
    let tilt: SIMD2<Float>
    /// Yaw, pitch and roll in degrees.
    let orientation: SIMD3<Float>
    let rotation: simd_float3x3
    /// The target's size in pixels.
    let resolution: SIMD2<Float>
}

/// What fills a texture slot.
enum MaterialSlotSource: Equatable {
    case base
    case input
    case noise
}

enum MaterialBindingError: Error, Equatable, CustomStringConvertible {
    /// Only the noise image can be an image argument for now.
    case unsupportedImageArgument(layer: Int, argument: UInt32)

    var description: String {
        switch self {
        case let .unsupportedImageArgument(layer, argument):
            "layer \(layer): argument \(argument) is an image other than the noise image"
        }
    }
}

/// How one layer is fed: its uniform blocks by role at the core's std140 offsets, and the source of each texture slot.
struct MaterialBinding {
    let layer: ReadyLayer
    /// In slot order.
    let slots: [MaterialSlotSource]

    init(layer: ReadyLayer, index: Int) throws {
        self.layer = layer
        slots = try layer.shader.textures.map { texture in
            try Self.slotSource(texture.role, layer: layer, index: index)
        }
    }

    /// The stage's uniform block as 32-bit words. Anything no role fills stays zero.
    func uniformWords(stage: Stage, inputs: MaterialFrameInputs) -> [UInt32] {
        let size = stage == .vertex ? layer.shader.vertexBlockSize : layer.shader.fragmentBlockSize
        var block = [UInt32](repeating: 0, count: max(Int(size), 16) / 4)
        for uniform in layer.shader.uniforms where uniform.stage == stage {
            let start = Int(uniform.offset) / 4
            for (position, word) in words(for: uniform.role, inputs: inputs).enumerated()
                where start + position < block.count {
                block[start + position] = word
            }
        }
        return block
    }
}

private extension MaterialBinding {
    static func slotSource(_ role: TextureRole, layer: ReadyLayer, index: Int) throws -> MaterialSlotSource {
        switch role {
        case .base:
            return .base
        case .input:
            return .input
        case .noise:
            return .noise
        case let .argument(position):
            guard imageArgument(of: layer, at: position) == .noise else {
                throw MaterialBindingError.unsupportedImageArgument(layer: index, argument: position)
            }
            return .noise
        }
    }

    static func imageArgument(of layer: ReadyLayer, at position: UInt32) -> ImageRef? {
        guard layer.args.indices.contains(Int(position)) else { return nil }
        switch layer.args[Int(position)] {
        case let .samplerFloat(image),
             let .samplerVec2(image),
             let .samplerVec3(image),
             let .samplerVec4(image):
            return image
        case .float,
             .vec2,
             .vec3,
             .vec4:
            return nil
        }
    }

    func words(for role: UniformRole, inputs: MaterialFrameInputs) -> [UInt32] {
        switch role {
        case .time:
            Self.floatWords([inputs.time])
        case .tilt:
            Self.floatWords([inputs.tilt.x, inputs.tilt.y])
        case .orientation:
            Self.floatWords([inputs.orientation.x, inputs.orientation.y, inputs.orientation.z])
        case .rotation:
            Self.matrixWords(inputs.rotation)
        case .resolution:
            Self.floatWords([inputs.resolution.x, inputs.resolution.y])
        case let .argument(position):
            argumentWords(at: position)
        case .samplingMode:
            [0]
        case .targetFlip:
            Self.floatWords([-1])
        }
    }

    func argumentWords(at position: UInt32) -> [UInt32] {
        guard layer.args.indices.contains(Int(position)) else { return [] }
        switch layer.args[Int(position)] {
        case let .float(bits):
            return [bits]
        case let .vec2(words),
             let .vec3(words),
             let .vec4(words):
            return words
        case .samplerFloat,
             .samplerVec2,
             .samplerVec3,
             .samplerVec4:
            return []
        }
    }

    /// std140 pads each column to 16 bytes.
    static func matrixWords(_ matrix: simd_float3x3) -> [UInt32] {
        [matrix.columns.0, matrix.columns.1, matrix.columns.2].flatMap { column in
            floatWords([column.x, column.y, column.z, 0])
        }
    }

    static func floatWords(_ values: [Float]) -> [UInt32] {
        values.map(\.bitPattern)
    }
}
