import Foundation
import Testing

@testable import polkadot_app

struct LocalStateEraserTests {
    private let temporaryDefaults: TemporaryDefaults
    private var defaults: UserDefaults { temporaryDefaults.defaults }

    init() throws {
        temporaryDefaults = try TemporaryDefaults()
    }

    /// Every stack's wallet comes from the entropy that is gone, so all of them lose their identity.
    @Test("the previous wallet's identity and progress go on every stack, device preferences stay")
    func erasesWalletStateOnly() {
        let stacks = [StackStorage.bundled, .imported]
        let erased = (LocalStateEraser.identityKeys + LocalStateEraser.walletProgressKeys).flatMap { setting in
            stacks.map { $0.key(setting.rawValue) }
        }
        let kept: [SettingsKey] = [.themeSelected, .selectedCurrencyCode, .playerTooltipShown]
        for key in erased + kept.map(\.rawValue) {
            defaults.set("value", forKey: key)
        }

        LocalStateEraser(defaults: defaults, logger: StubLogger()).eraseUserState()

        #expect(erased.filter { defaults.object(forKey: $0) != nil } == [])
        #expect(kept.filter { defaults.string(forKey: $0.rawValue) == nil } == [])
    }
}
