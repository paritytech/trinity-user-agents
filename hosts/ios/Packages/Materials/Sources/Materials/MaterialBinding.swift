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
    /// The finger's last position, then where that touch went down, in the enclosing Touch node's unit square.
    var touch: SIMD4<Float> = .zero
    /// 1 while the finger is down and 0 otherwise, then seconds since it last went down or lifted.
    var touchState: SIMD2<Float> = SIMD2(0, -1)
    var elapsed: Float = 0
    var replay: Float = 0
}

/// What fills a texture slot.
enum MaterialSlotSource: Equatable {
    case base
    case input
    case noise
    /// The trail of the enclosing Touch node.
    case trail
    /// The image the layer's argument at this index names.
    case image(argument: UInt32)
}

extension MaterialSlotSource {
    var imageArgument: UInt32? {
        if case let .image(argument) = self { argument } else { nil }
    }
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
            switch layer.imageArgument(at: position) {
            case .noise: .noise
            case .trail: .trail
            case .source,
                 nil: .image(argument: position)
            }
        }
    }
}

private extension MaterialSlotSource {
    func isFloat(inputIsFloat: Bool) -> Bool {
        switch self {
        case .base,
             .noise,
             .trail:
            false
        case .input:
            inputIsFloat
        case .image:
            true
        }
    }
}

extension ReadyLayer {
    /// Whether a frame of this layer depends on the host clock, beyond the surface time its shader reads.
    var readsTouchClock: Bool {
        args.contains { [.touchState, .elapsed, .replay].contains($0) }
    }

    /// Whether this layer samples the trail of the enclosing Touch node.
    var readsTrail: Bool {
        args.contains { $0.sampledImage?.image == .trail }
    }

    /// Whether this layer reads the enclosing Touch node: the finger, its clock or its trail.
    var readsTouch: Bool {
        args.contains(.touch) || readsTouchClock || readsTrail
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
             .samplerVec4,
             .touch,
             .touchState,
             .elapsed,
             .replay:
            return []
        }
    }

    func touchValue(at position: UInt32) -> FrameUniform.Value? {
        guard args.indices.contains(Int(position)) else { return nil }
        switch args[Int(position)] {
        case .touch: return .touch
        case .touchState: return .touchState
        case .elapsed: return .elapsed
        case .replay: return .replay
        default: return nil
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
            if let frameUniform = FrameUniform(role: uniform.role, layer: layer, start: start) {
                frameUniforms.append(frameUniform)
                continue
            }
            let staticValues = uniform.role.staticWords(in: layer, shaderFiltered: shaderFiltered)
            for (position, word) in staticValues.enumerated() where start + position < words.count {
                words[start + position] = word
            }
        }
        self.words = words
        self.frameUniforms = frameUniforms
    }
}

private extension UniformRole {
    func staticWords(in layer: ReadyLayer, shaderFiltered: [Bool]) -> [UInt32] {
        switch self {
        case let .argument(position):
            layer.argumentWords(at: position)
        case let .samplingMode(slot):
            [shaderFiltered.indices.contains(Int(slot)) && shaderFiltered[Int(slot)] ? 1 : 0]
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
}

/// A uniform whose words change every frame, with the word its first value lands on.
private struct FrameUniform {
    enum Value {
        case time
        case tilt
        case orientation
        case rotation
        case resolution
        case touch
        case touchState
        case elapsed
        case replay
    }

    let value: Value
    let start: Int

    /// Nil for the uniforms whose words are fixed when the binding is made.
    init?(role: UniformRole, layer: ReadyLayer, start: Int) {
        switch role {
        case .time: value = .time
        case .tilt: value = .tilt
        case .orientation: value = .orientation
        case .rotation: value = .rotation
        case .resolution: value = .resolution
        case let .argument(position):
            guard let touchValue = layer.touchValue(at: position) else { return nil }
            value = touchValue
        case .samplingMode,
             .targetFlip:
            return nil
        }
        self.start = start
    }

    /// Words past the end of the block are dropped.
    func write(_ inputs: MaterialFrameInputs, into words: inout [UInt32]) {
        switch value {
        case .time:
            words.setFloat(inputs.time, at: start)
        case .tilt:
            words.setFloats([inputs.tilt.x, inputs.tilt.y], at: start)
        case .orientation:
            words.setFloats([inputs.orientation.x, inputs.orientation.y, inputs.orientation.z], at: start)
        case .rotation:
            words.setPaddedVector(inputs.rotation.columns.0, at: start)
            words.setPaddedVector(inputs.rotation.columns.1, at: start + 4)
            words.setPaddedVector(inputs.rotation.columns.2, at: start + 8)
        case .resolution:
            words.setFloats([inputs.resolution.x, inputs.resolution.y], at: start)
        case .touch:
            words.setFloats([inputs.touch.x, inputs.touch.y, inputs.touch.z, inputs.touch.w], at: start)
        case .touchState:
            words.setFloats([inputs.touchState.x, inputs.touchState.y], at: start)
        case .elapsed:
            words.setFloat(inputs.elapsed, at: start)
        case .replay:
            words.setFloat(inputs.replay, at: start)
        }
    }
}

private extension [UInt32] {
    mutating func setFloat(_ value: Float, at index: Int) {
        guard indices.contains(index) else { return }
        self[index] = value.bitPattern
    }

    mutating func setFloats(_ values: [Float], at index: Int) {
        for (offset, value) in values.enumerated() {
            setFloat(value, at: index + offset)
        }
    }

    /// A vec3 padded to four words, as std140 lays out each column of a mat3.
    mutating func setPaddedVector(_ vector: SIMD3<Float>, at index: Int) {
        setFloat(vector.x, at: index)
        setFloat(vector.y, at: index + 1)
        setFloat(vector.z, at: index + 2)
        setFloat(0, at: index + 3)
    }
}
