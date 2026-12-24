import Foundation
import Materials
import TrUAPIHost

struct NoMaterialImages: MaterialImageLoaderProtocol {
    func bytes(for _: ImageSource) async throws -> Data {
        throw CancellationError()
    }
}
