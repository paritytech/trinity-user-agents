import Foundation
import Testing

@testable import polkadot_app

struct LocalStateEraserTests {
    /// Every stack's wallet comes from the entropy that is gone, so all of them lose their identity.
    @Test("the previous wallet's identity and progress go on every stack, device preferences stay")
    func erasesWalletStateOnly() throws {
        let suiteName = UUID().uuidString
        let defaults = try #require(UserDefaults(suiteName: suiteName))
        defer { defaults.removePersistentDomain(forName: suiteName) }
        let stacks = [StackStorage(name: nil), StackStorage(name: "stack-0123456789abcdef0123456789abcdef")]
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
