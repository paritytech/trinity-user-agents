import Foundation
import KeyDerivation

final class FixedRootEntropyManager: RootEntropyManaging {
    private var entropy: Data
    var hasEntropy: Bool

    init(entropy: Data = Data(repeating: 0x01, count: 16), hasEntropy: Bool = true) {
        self.entropy = entropy
        self.hasEntropy = hasEntropy
    }

    func fetchRootEntropy() throws -> Data {
        entropy
    }

    func createRootEntropy(_ entropy: Data) throws {
        self.entropy = entropy
    }

    func hasRootEntropy() throws -> Bool {
        hasEntropy
    }
}
