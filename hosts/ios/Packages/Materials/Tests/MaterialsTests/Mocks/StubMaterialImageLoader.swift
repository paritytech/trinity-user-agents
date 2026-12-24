import Foundation
import os
import TrUAPIHost

@testable import Materials

/// Serves the bytes it was given and throws for every other source. Records each source it was asked for.
struct StubMaterialImageLoader: MaterialImageLoaderProtocol {
    struct Missing: Error {}

    let images: [ImageSource: Data]
    let requests = OSAllocatedUnfairLock(initialState: [ImageSource]())

    init(images: [ImageSource: Data] = [:]) {
        self.images = images
    }

    func bytes(for source: ImageSource) async throws -> Data {
        requests.withLock { $0.append(source) }
        guard let bytes = images[source] else { throw Missing() }
        return bytes
    }
}
