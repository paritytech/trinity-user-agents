import Foundation
import TrUAPIHost

/// The stack this build bundles, and the directory of the core database that keeps the newer copies the core fetched.
protocol BundledStackProviderProtocol {
    func bundledStack() throws -> BundledStack
    func coreDatabaseDirectory() throws -> String
}

struct BundledStackProvider: BundledStackProviderProtocol {
    func bundledStack() throws -> BundledStack {
        try TrUAPIBundledStack.load()
    }

    func coreDatabaseDirectory() throws -> String {
        try TrUAPIHostRuntimeProvider.coreDatabaseDirectory()
    }
}
