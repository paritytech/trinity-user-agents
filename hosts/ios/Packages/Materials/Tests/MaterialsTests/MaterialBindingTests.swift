import Foundation
import simd
import Testing
import TrUAPIHost

@testable import Materials

/// The core hands each layer its uniforms by role at std140 offsets. A word in the wrong place reads as a wrong
/// colour or a frozen highlight with nothing to report it, so the packing is pinned here.
@Suite("Material binding")
struct MaterialBindingTests {
    private static let inputs = MaterialFrameInputs(
        time: 2.5,
        tilt: SIMD2(0.25, -0.5),
        orientation: SIMD3(10, 20, 30),
        rotation: simd_float3x3(SIMD3(1, 2, 3), SIMD3(4, 5, 6), SIMD3(7, 8, 9)),
        resolution: SIMD2(300, 200)
    )

    @Test func everyRoleLandsAtItsOffsetInItsStage() {
        let floatArgument: UInt32 = 0x3F80_0000
        let vectorArgument: [UInt32] = [0x4000_0000, 0x4040_0000, 0x4080_0000]
        let binding = MaterialBinding(
            layer: layer(
                uniforms: [
                    uniform(.targetFlip, kind: .float, stage: .vertex, offset: 0),
                    uniform(.resolution, kind: .vec2, stage: .vertex, offset: 8),
                    uniform(.time, kind: .float, stage: .fragment, offset: 0),
                    uniform(.tilt, kind: .vec2, stage: .fragment, offset: 8),
                    uniform(.orientation, kind: .vec3, stage: .fragment, offset: 16),
                    uniform(.argument(0), kind: .float, stage: .fragment, offset: 28),
                    uniform(.argument(1), kind: .vec3, stage: .fragment, offset: 32),
                    uniform(.samplingMode(0), kind: .int, stage: .fragment, offset: 44)
                ],
                vertexBlockSize: 16,
                fragmentBlockSize: 48,
                args: [.float(floatArgument), .vec3(vectorArgument)]
            )
        )

        let blocks = [
            binding.uniformWords(stage: .vertex, inputs: Self.inputs),
            binding.uniformWords(stage: .fragment, inputs: Self.inputs)
        ]

        #expect(blocks == [
            floats([-1, 0, 300, 200]),
            floats([2.5, 0, 0.25, -0.5, 10, 20, 30]) + [floatArgument] + vectorArgument + [0]
        ])
    }

    /// The host fills the touch arguments each frame from the enclosing Touch node, at the offsets the core gives, so
    /// a word in the wrong place draws the finger somewhere else.
    @Test func touchArgumentsLandAtTheirOffsets() {
        // Given
        var inputs = Self.inputs
        inputs.touch = SIMD4(0.1, 0.2, 0.3, 0.4)
        inputs.touchState = SIMD2(1, 0.75)
        inputs.elapsed = 9
        inputs.replay = 4
        let binding = MaterialBinding(
            layer: layer(
                uniforms: [
                    uniform(.argument(0), kind: .vec4, stage: .fragment, offset: 0),
                    uniform(.argument(1), kind: .vec2, stage: .fragment, offset: 16),
                    uniform(.argument(2), kind: .float, stage: .fragment, offset: 24),
                    uniform(.argument(3), kind: .float, stage: .fragment, offset: 28)
                ],
                fragmentBlockSize: 32,
                args: [.touch, .touchState, .elapsed, .replay]
            )
        )

        // When
        let block = binding.uniformWords(stage: .fragment, inputs: inputs)

        // Then
        #expect(block == floats([0.1, 0.2, 0.3, 0.4, 1, 0.75, 9, 4]))
    }

    /// The trail is the host's own texture, never an image to load or a float texture to filter in the shader.
    @Test func aTrailArgumentTakesTheTrailSlot() {
        // Given
        let trailLayer = layer(textures: [.argument(0)], args: [.samplerFloat(.trail)])

        // When
        let binding = MaterialBinding(layer: trailLayer, inputIsFloat: false, floatFilterable: false)

        // Then
        #expect(binding.slots == [.trail])
        #expect(binding.shaderFiltered == [false])
    }

    @Test func rotationPadsEachColumnToFourWords() {
        let binding = MaterialBinding(
            layer: layer(
                uniforms: [uniform(.rotation, kind: .mat3, stage: .fragment, offset: 16)],
                fragmentBlockSize: 64
            )
        )

        let block = binding.uniformWords(stage: .fragment, inputs: Self.inputs)

        #expect(block == floats([0, 0, 0, 0, 1, 2, 3, 0, 4, 5, 6, 0, 7, 8, 9, 0]))
    }

    @Test func floatArgumentsKeepTheirExactBitPatterns() {
        let quietNaNWithPayload: UInt32 = 0x7FC0_1234
        let negativeZero: UInt32 = 0x8000_0000
        let binding = MaterialBinding(
            layer: layer(
                uniforms: [
                    uniform(.argument(0), kind: .float, stage: .fragment, offset: 0),
                    uniform(.argument(1), kind: .vec2, stage: .fragment, offset: 8)
                ],
                fragmentBlockSize: 16,
                args: [.float(quietNaNWithPayload), .vec2([negativeZero, 1])]
            )
        )

        let block = binding.uniformWords(stage: .fragment, inputs: Self.inputs)

        #expect(block == [quietNaNWithPayload, 0, negativeZero, 1])
    }

    @Test func unknownOrAbsentValuesWriteZeros() {
        let binding = MaterialBinding(
            layer: layer(
                uniforms: [
                    uniform(.argument(7), kind: .vec4, stage: .fragment, offset: 0),
                    uniform(.argument(0), kind: .float, stage: .fragment, offset: 16),
                    uniform(.time, kind: .float, stage: .fragment, offset: 64)
                ],
                fragmentBlockSize: 32,
                args: [.samplerFloat(.noise)]
            )
        )

        let block = binding.uniformWords(stage: .fragment, inputs: Self.inputs)

        #expect(block == [UInt32](repeating: 0, count: 8))
    }

    @Test func emptyBlockStillTakesSixteenBytes() {
        let binding = MaterialBinding(layer: layer())

        #expect(binding.uniformWords(stage: .vertex, inputs: Self.inputs) == [0, 0, 0, 0])
    }

    @Test func eachTextureSlotGetsItsSource() {
        let binding = MaterialBinding(
            layer: layer(
                textures: [.base, .input, .noise, .argument(1), .argument(2)],
                args: [.float(0), .samplerVec4(.noise), .samplerFloat(.source(.archive("grain.png")))]
            )
        )

        #expect(binding.slots == [.base, .input, .noise, .noise, .image(argument: 2)])
    }

    /// Mode 0 is the GPU's sampling and mode 1 is shader filtering from nearest samples. The first layer reads the
    /// 8-bit base, so its input is never shader filtered.
    @Test(arguments: SamplingCase.all)
    private func samplingModeFollowsWhetherTheDeviceCanFilterFloats(_ testCase: SamplingCase) {
        let binding = MaterialBinding(
            layer: samplingLayer(),
            inputIsFloat: testCase.inputIsFloat,
            floatFilterable: testCase.floatFilterable
        )

        #expect(binding.uniformWords(stage: .fragment, inputs: Self.inputs) == testCase.expectedWords)
    }

    private struct SamplingCase: Sendable, CustomTestStringConvertible {
        let testDescription: String
        let inputIsFloat: Bool
        let floatFilterable: Bool
        let expectedWords: [UInt32]

        static let all: [SamplingCase] = [
            SamplingCase(
                testDescription: "device filters floats: GPU samples every slot",
                inputIsFloat: true,
                floatFilterable: true,
                expectedWords: [0, 0, 0, 0]
            ),
            SamplingCase(
                testDescription: "no float filtering: float input and image are shader filtered",
                inputIsFloat: true,
                floatFilterable: false,
                expectedWords: [0, 1, 1, 0]
            ),
            SamplingCase(
                testDescription: "first layer reads the 8-bit base: input keeps GPU sampling",
                inputIsFloat: false,
                floatFilterable: false,
                expectedWords: [0, 0, 1, 0]
            )
        ]
    }
}

private extension MaterialBinding {
    /// For checks that do not depend on how slots are sampled.
    init(layer: ReadyLayer) {
        self.init(layer: layer, inputIsFloat: false, floatFilterable: true)
    }
}

private func floats(_ values: [Float]) -> [UInt32] {
    values.map(\.bitPattern)
}

private func uniform(_ role: UniformRole, kind: UniformKind, stage: Stage, offset: UInt32) -> Uniform {
    Uniform(name: "u\(offset)", kind: kind, stage: stage, offset: offset, role: role)
}

private func samplingLayer() -> ReadyLayer {
    layer(
        uniforms: [
            uniform(.samplingMode(0), kind: .int, stage: .fragment, offset: 0),
            uniform(.samplingMode(1), kind: .int, stage: .fragment, offset: 4),
            uniform(.samplingMode(2), kind: .int, stage: .fragment, offset: 8),
            uniform(.samplingMode(3), kind: .int, stage: .fragment, offset: 12)
        ],
        fragmentBlockSize: 16,
        textures: [.base, .input, .argument(0), .noise],
        args: [.samplerVec2(.source(.bulletin("cid")))]
    )
}

private func layer(
    uniforms: [Uniform] = [],
    vertexBlockSize: UInt32 = 0,
    fragmentBlockSize: UInt32 = 0,
    textures: [TextureRole] = [],
    args: [Parameter] = []
) -> ReadyLayer {
    ReadyLayer(
        material: Data(repeating: 0, count: 32),
        shader: MaterialShader(
            vertex: "",
            fragment: "",
            uniforms: uniforms,
            vertexBlockSize: vertexBlockSize,
            fragmentBlockSize: fragmentBlockSize,
            textures: textures.enumerated().map { Texture(name: "r_\($0.offset)", role: $0.element) },
            readsTime: false,
            readsMotion: false
        ),
        args: args
    )
}
