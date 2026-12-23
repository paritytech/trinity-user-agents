import Foundation
import TrUAPIHost
@testable import polkadot_app

extension LaunchedServices {
    static let stub = try! LaunchedServices(StackServices(
        chains: [],
        hopNodes: [],
        dub: "https://dub.example.com/",
        turn: "https://turn.example.com/",
        ipfsGateway: "https://ipfs.example.com/ipfs/",
        dotnsContentResolver: Data(repeating: 0xD2, count: 20),
        dotnsRegistry: nil,
        accountDataStore: nil,
        coinageInstance: 0,
        paymentAsset: nil
    ))
}
