import Foundation
import Testing
import TrUAPIHost

/// The orientation Material's layer as the core writes it: its shaders with the uniforms, texture slots and block
/// sizes those shaders read. The GPU compiles and draws it.
final class OrientationLayerFixture {
    static func layer(material byte: UInt8, fragment: String) throws -> ReadyLayer {
        try ReadyLayer(
            material: Data(repeating: byte, count: 32),
            shader: MaterialShader(
                vertex: source("orientation.vertex"),
                fragment: fragment,
                uniforms: [
                    Uniform(name: "_shaderlab_target_flip", kind: .float, stage: .vertex, offset: 0, role: .targetFlip),
                    Uniform(name: "sl_time", kind: .float, stage: .fragment, offset: 0, role: .time),
                    Uniform(name: "sl_tilt", kind: .vec2, stage: .fragment, offset: 8, role: .tilt),
                    Uniform(name: "sl_resolution", kind: .vec2, stage: .fragment, offset: 16, role: .resolution),
                    Uniform(name: "sl_orientation", kind: .vec3, stage: .fragment, offset: 32, role: .orientation),
                    Uniform(name: "sl_rotation", kind: .mat3, stage: .fragment, offset: 48, role: .rotation),
                    Uniform(
                        name: "_shaderlab_sampling_r_input",
                        kind: .int,
                        stage: .fragment,
                        offset: 96,
                        role: .samplingMode(1)
                    )
                ],
                vertexBlockSize: 16,
                fragmentBlockSize: 112,
                textures: [
                    Texture(name: "r_base", role: .base),
                    Texture(name: "r_input", role: .input),
                    Texture(name: "r_noise", role: .noise)
                ],
                readsTime: false,
                readsMotion: false
            ),
            args: []
        )
    }

    static func source(_ name: String) throws -> String {
        let url = try #require(
            Bundle(for: Self.self).url(forResource: name, withExtension: "msl"),
            "missing fixture \(name).msl"
        )
        return try String(contentsOf: url, encoding: .utf8)
    }
}
