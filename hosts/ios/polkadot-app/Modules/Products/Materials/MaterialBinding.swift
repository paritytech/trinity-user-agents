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
            Self.slotSource(texture.role, layer: layer)
        }
        shaderFiltered = slots.map { source in
            !floatFilterable && Self.isFloat(source, inputIsFloat: inputIsFloat)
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
    static func slotSource(_ role: TextureRole, layer: ReadyLayer) -> MaterialSlotSource {
        switch role {
        case .base:
            .base
        case .input:
            .input
        case .noise:
            .noise
        case let .argument(position):
            imageArgument(of: layer, at: position) == .noise ? .noise : .image(argument: position)
        }
    }

    static func isFloat(_ source: MaterialSlotSource, inputIsFloat: Bool) -> Bool {
        switch source {
        case .base,
             .noise:
            false
        case .input:
            inputIsFloat
        case .image:
            true
        }
    }

    static func imageArgument(of layer: ReadyLayer, at position: UInt32) -> ImageRef? {
        guard layer.args.indices.contains(Int(position)) else { return nil }
        return layer.args[Int(position)].sampledImage?.image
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
        case let .samplingMode(slot):
            [samplingMode(ofSlot: slot)]
        case .targetFlip:
            Self.floatWords([-1])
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
