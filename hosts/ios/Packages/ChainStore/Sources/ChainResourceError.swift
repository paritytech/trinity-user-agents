import Foundation

public enum ChainResourceError: Error {
    case connectionUnavailable
    case runtimeMetadaUnavailable
    case noChainGenesis(String)
}
