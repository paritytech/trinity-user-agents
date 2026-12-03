import simd
import TrUAPIHost

/// The per-frame values the uniform roles read.
struct MaterialFrameInputs: Equatable {
    let time: Float
    /// Gamma over 90 and beta over 90.
    let tilt: SIMD2<Float>
    /// Alpha, beta and gamma in degrees.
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
    /// The image the layer's argument at this index names.
    case image(argument: UInt32)
}

/// How one layer is fed: its uniform blocks by role at the core's std140 offsets, and the source of each texture slot.
struct MaterialBinding {
    let layer: ReadyLayer
    /// In slot order.
    let slots: [MaterialSlotSource]
    /// In slot order. True where the shader filters a float texture the device cannot filter.
    let shaderFiltered: [Bool]

    /// `inputIsFloat`: the `input` slot is a 32-bit float texture, true after the first layer.
    init(layer: ReadyLayer, inputIsFloat: Bool, floatFilterable: Bool) {
        self.layer = layer
        slots = layer.shader.textures.map { texture in
            texture.role.source(in: layer)
        }
        shaderFiltered = slots.map { source in
            !floatFilterable && source.isFloat(inputIsFloat: inputIsFloat)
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

private extension TextureRole {
    func source(in layer: ReadyLayer) -> MaterialSlotSource {
        switch self {
        case .base:
            .base
        case .input:
            .input
        case .noise:
            .noise
        case let .argument(position):
            layer.imageArgument(at: position) == .noise ? .noise : .image(argument: position)
        }
    }
}

private extension MaterialSlotSource {
    func isFloat(inputIsFloat: Bool) -> Bool {
        switch self {
        case .base,
             .noise:
            false
        case .input:
            inputIsFloat
        case .image:
            true
        }
    }
}

private extension ReadyLayer {
    func imageArgument(at position: UInt32) -> ImageRef? {
        guard args.indices.contains(Int(position)) else { return nil }
        return args[Int(position)].sampledImage?.image
    }
}

private extension MaterialBinding {
    func words(for role: UniformRole, inputs: MaterialFrameInputs) -> [UInt32] {
        switch role {
        case .time:
            [inputs.time].bitWords
        case .tilt:
            [inputs.tilt.x, inputs.tilt.y].bitWords
        case .orientation:
            [inputs.orientation.x, inputs.orientation.y, inputs.orientation.z].bitWords
        case .rotation:
            inputs.rotation.std140Words
        case .resolution:
            [inputs.resolution.x, inputs.resolution.y].bitWords
        case let .argument(position):
            argumentWords(at: position)
        case let .samplingMode(slot):
            [samplingMode(ofSlot: slot)]
        case .targetFlip:
            [-1].bitWords
        }
    }

    func samplingMode(ofSlot slot: UInt32) -> UInt32 {
        guard shaderFiltered.indices.contains(Int(slot)) else { return 0 }
        return shaderFiltered[Int(slot)] ? 1 : 0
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
}

private extension [Float] {
    var bitWords: [UInt32] {
        map(\.bitPattern)
    }
}

private extension simd_float3x3 {
    /// Column after column, each padded to four floats as std140 lays out a mat3.
    var std140Words: [UInt32] {
        [columns.0, columns.1, columns.2].flatMap { column in
            [column.x, column.y, column.z, 0].bitWords
        }
    }
}
