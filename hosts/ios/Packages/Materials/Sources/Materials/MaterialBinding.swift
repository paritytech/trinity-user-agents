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
    private let vertexBlock: StageBlock
    private let fragmentBlock: StageBlock

    /// `inputIsFloat`: the `input` slot is a 32-bit float texture, true after the first layer.
    init(layer: ReadyLayer, inputIsFloat: Bool, floatFilterable: Bool) {
        self.layer = layer
        slots = layer.shader.textures.map { texture in
            texture.role.source(in: layer)
        }
        shaderFiltered = slots.map { source in
            !floatFilterable && source.isFloat(inputIsFloat: inputIsFloat)
        }
        vertexBlock = StageBlock(stage: .vertex, layer: layer, shaderFiltered: shaderFiltered)
        fragmentBlock = StageBlock(stage: .fragment, layer: layer, shaderFiltered: shaderFiltered)
    }

    /// The stage's uniform block as 32-bit words. Anything no role fills stays zero.
    func uniformWords(stage: Stage, inputs: MaterialFrameInputs) -> [UInt32] {
        let block = stage == .vertex ? vertexBlock : fragmentBlock
        var words = block.words
        for uniform in block.frameUniforms {
            uniform.write(inputs, into: &words)
        }
        return words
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

    func argumentWords(at position: UInt32) -> [UInt32] {
        guard args.indices.contains(Int(position)) else { return [] }
        switch args[Int(position)] {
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

/// One stage's uniform block. The words that never change are written once here. The per-frame uniforms are listed
/// with the word they start at.
private struct StageBlock {
    let words: [UInt32]
    let frameUniforms: [FrameUniform]

    init(stage: Stage, layer: ReadyLayer, shaderFiltered: [Bool]) {
        let size = stage == .vertex ? layer.shader.vertexBlockSize : layer.shader.fragmentBlockSize
        var words = [UInt32](repeating: 0, count: max(Int(size), 16) / 4)
        var frameUniforms: [FrameUniform] = []
        for uniform in layer.shader.uniforms where uniform.stage == stage {
            let start = Int(uniform.offset) / 4
            if let frameUniform = FrameUniform(role: uniform.role, start: start) {
                frameUniforms.append(frameUniform)
                continue
            }
            let staticValues = Self.staticWords(for: uniform.role, layer: layer, shaderFiltered: shaderFiltered)
            for (position, word) in staticValues.enumerated() where start + position < words.count {
                words[start + position] = word
            }
        }
        self.words = words
        self.frameUniforms = frameUniforms
    }
}

private extension StageBlock {
    static func staticWords(for role: UniformRole, layer: ReadyLayer, shaderFiltered: [Bool]) -> [UInt32] {
        switch role {
        case let .argument(position):
            layer.argumentWords(at: position)
        case let .samplingMode(slot):
            [samplingMode(ofSlot: slot, shaderFiltered: shaderFiltered)]
        case .targetFlip:
            [Float(-1).bitPattern]
        case .time,
             .tilt,
             .orientation,
             .rotation,
             .resolution:
            []
        }
    }

    static func samplingMode(ofSlot slot: UInt32, shaderFiltered: [Bool]) -> UInt32 {
        guard shaderFiltered.indices.contains(Int(slot)) else { return 0 }
        return shaderFiltered[Int(slot)] ? 1 : 0
    }
}

/// A uniform whose words change every frame, with the word its first value lands on.
private struct FrameUniform {
    let role: UniformRole
    let start: Int

    /// Nil for the roles whose words are fixed when the binding is made.
    init?(role: UniformRole, start: Int) {
        switch role {
        case .time,
             .tilt,
             .orientation,
             .rotation,
             .resolution:
            self.role = role
            self.start = start
        case .argument,
             .samplingMode,
             .targetFlip:
            return nil
        }
    }

    /// Words past the end of the block are dropped.
    func write(_ inputs: MaterialFrameInputs, into words: inout [UInt32]) {
        switch role {
        case .time:
            words.setFloat(inputs.time, at: start)
        case .tilt:
            words.setFloat(inputs.tilt.x, at: start)
            words.setFloat(inputs.tilt.y, at: start + 1)
        case .orientation:
            words.setFloat(inputs.orientation.x, at: start)
            words.setFloat(inputs.orientation.y, at: start + 1)
            words.setFloat(inputs.orientation.z, at: start + 2)
        case .rotation:
            words.setPaddedVector(inputs.rotation.columns.0, at: start)
            words.setPaddedVector(inputs.rotation.columns.1, at: start + 4)
            words.setPaddedVector(inputs.rotation.columns.2, at: start + 8)
        case .resolution:
            words.setFloat(inputs.resolution.x, at: start)
            words.setFloat(inputs.resolution.y, at: start + 1)
        case .argument,
             .samplingMode,
             .targetFlip:
            break
        }
    }
}

private extension [UInt32] {
    mutating func setFloat(_ value: Float, at index: Int) {
        guard indices.contains(index) else { return }
        self[index] = value.bitPattern
    }

    /// A vec3 padded to four words, as std140 lays out each column of a mat3.
    mutating func setPaddedVector(_ vector: SIMD3<Float>, at index: Int) {
        setFloat(vector.x, at: index)
        setFloat(vector.y, at: index + 1)
        setFloat(vector.z, at: index + 2)
        setFloat(0, at: index + 3)
    }
}
