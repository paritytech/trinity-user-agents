import Metal

extension GPUContext {
    public func prepareBaseConversion() async throws {
        try await Task.detached { _ = try self.displayP3ToSRGBPipelineState() }.value
    }

    /// The screen is Display P3, so a Base drawn in its space skips Core Graphics' per-pixel conversion. This pass
    /// converts those bytes to the sRGB the materials expect, on the materials queue so every frame reads it after.
    /// The source is premultiplied, so the pass unpremultiplies it before converting.
    func convertToSRGB(_ source: MTLTexture, into destination: MTLTexture) throws {
        let pipeline = try displayP3ToSRGBPipelineState()
        guard let commandBuffer = queue(for: .materials).makeCommandBuffer() else {
            throw GPUContextError.resourceUnavailable("command buffer")
        }
        let pass = MTLRenderPassDescriptor()
        pass.colorAttachments[0].texture = destination
        pass.colorAttachments[0].loadAction = .dontCare
        pass.colorAttachments[0].storeAction = .store
        guard let encoder = commandBuffer.makeRenderCommandEncoder(descriptor: pass) else {
            throw GPUContextError.resourceUnavailable("render encoder")
        }
        encoder.setRenderPipelineState(pipeline)
        encoder.setFragmentTexture(source, index: 0)
        encoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
        encoder.endEncoding()
        commandBuffer.commit()
    }

    /// Compiled on first use. `prepareBaseConversion()` normally warms it off the caller's thread. This synchronous
    /// path is the fallback, because `texture(width:height:draw:)` cannot await the async pipeline cache.
    private func displayP3ToSRGBPipelineState() throws -> MTLRenderPipelineState {
        try displayP3ToSRGBPipeline.withLockUnchecked { cached in
            if let cached { return cached }
            let options = MTLCompileOptions()
            options.languageVersion = .version3_1
            let library: MTLLibrary
            do {
                library = try device.makeLibrary(source: Self.displayP3ToSRGBSource, options: options)
            } catch {
                throw GPUContextError.libraryFailed(function: "displayP3_to_sRGB", reason: "\(error)")
            }
            guard
                let vertexFunction = library.makeFunction(name: "displayP3_to_sRGB_vertex"),
                let fragmentFunction = library.makeFunction(name: "displayP3_to_sRGB_fragment")
            else { throw GPUContextError.functionMissing("displayP3_to_sRGB") }
            let descriptor = MTLRenderPipelineDescriptor()
            descriptor.vertexFunction = vertexFunction
            descriptor.fragmentFunction = fragmentFunction
            descriptor.colorAttachments[0].pixelFormat = .bgra8Unorm
            do {
                let state = try device.makeRenderPipelineState(descriptor: descriptor)
                cached = state
                return state
            } catch {
                throw GPUContextError.pipelineFailed(reason: "\(error)")
            }
        }
    }

    private static let displayP3ToSRGBSource = """
    #include <metal_stdlib>
    using namespace metal;

    vertex float4 displayP3_to_sRGB_vertex(uint vertexID [[vertex_id]]) {
        uint2 corner = uint2((vertexID << 1) & 2, vertexID & 2);
        return float4(float2(corner) * 2.0 - 1.0, 0.0, 1.0);
    }

    float3 decodeSRGB(float3 c) {
        return select(pow((c + 0.055) / 1.055, float3(2.4)), c / 12.92, c <= 0.04045);
    }

    float3 encodeSRGB(float3 c) {
        return select(1.055 * pow(c, float3(1.0 / 2.4)) - 0.055, 12.92 * c, c <= 0.0031308);
    }

    fragment float4 displayP3_to_sRGB_fragment(float4 position [[position]],
                                               texture2d<float> source [[texture(0)]]) {
        float4 texel = source.read(uint2(position.xy));
        texel.rgb = texel.a > 0.0 ? texel.rgb / texel.a : float3(0.0);
        float3 linearP3 = decodeSRGB(texel.rgb);
        float3 linearSRGB = float3(
            1.2249401 * linearP3.r - 0.2249404 * linearP3.g,
            -0.0420569 * linearP3.r + 1.0420571 * linearP3.g,
            -0.0196376 * linearP3.r - 0.0786361 * linearP3.g + 1.0982735 * linearP3.b
        );
        return float4(encodeSRGB(saturate(linearSRGB)), texel.a);
    }
    """
}
