import Accelerate
import CoreGraphics
import Foundation
import Metal

extension GPUContext {
    /// The format and the channels it keeps of each RGBA pixel.
    static func floatFormat(channels: Int) -> (MTLPixelFormat, Int) {
        switch channels {
        case ...1:
            (.r32Float, 1)
        case 2:
            (.rg32Float, 2)
        default:
            (.rgba32Float, 4)
        }
    }

    /// The first `kept` floats of every RGBA pixel, row after row with no padding.
    static func keptFloats(of rgba: vImage_Buffer, width: Int, height: Int, kept: Int) -> [Float] {
        var values = [Float](repeating: 0, count: width * height * kept)
        values.withUnsafeMutableBufferPointer { output in
            guard let outputBase = output.baseAddress else { return }
            for row in 0 ..< height {
                let input = rgba.data.advanced(by: row * rgba.rowBytes).assumingMemoryBound(to: Float.self)
                vDSP_mmov(
                    input,
                    outputBase.advanced(by: row * width * kept),
                    vDSP_Length(kept),
                    vDSP_Length(width),
                    4,
                    vDSP_Length(kept)
                )
            }
        }
        return values
    }
}

extension CGImage {
    /// The first `kept` channels of every pixel of this image, as floats from 0 to 1.
    func floatChannels(_ kept: Int) throws -> [Float] {
        try withFloatRGBA { rgba in
            GPUContext.keptFloats(of: rgba, width: width, height: height, kept: kept)
        }
    }

    /// Calls `body` with the image as 32-bit float RGBA, four floats a pixel. The buffer is freed when `body` returns.
    private func withFloatRGBA<Output>(_ body: (vImage_Buffer) throws -> Output) throws -> Output {
        let bitmapInfo = CGBitmapInfo(rawValue: CGImageAlphaInfo.last.rawValue)
            .union(.floatComponents)
            .union(.byteOrder32Little)
        guard
            let colorSpace = CGColorSpace(name: CGColorSpace.sRGB),
            var format = vImage_CGImageFormat(
                bitsPerComponent: 32,
                bitsPerPixel: 128,
                colorSpace: colorSpace,
                bitmapInfo: bitmapInfo
            )
        else { throw GPUContextError.bitmapUnavailable }
        var buffer = vImage_Buffer()
        guard vImageBuffer_InitWithCGImage(&buffer, &format, nil, self, vImage_Flags(kvImageNoFlags)) == kvImageNoError
        else { throw GPUContextError.bitmapUnavailable }
        defer { free(buffer.data) }
        return try body(buffer)
    }
}
