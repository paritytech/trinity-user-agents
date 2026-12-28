#if TESTNET_FEATURE
    import Keystore_iOS
    import Testing

    @testable import polkadot_app

    struct AppFactoryResetCheckerTests {
        /// The reset deletes the seed and every stack's data, and a restarted test network forgets every username.
        @Test("a lost username asks for the reset only on the build's own stack", arguments: [
            (StackStorage.bundled, true),
            (.imported, false)
        ])
        func lostUsername(stack: StackStorage, needsReset: Bool) async throws {
            let usernameStorage = UsernameStorage(settingsManager: InMemorySettingsManager())
            usernameStorage.usernameClaimed = true
            let checker = try AppFactoryResetChecker(
                stack: stack,
                storage: usernameStorage,
                walletRepo: MockWalletManagerRepository(),
                identityService: StubIdentityService(name: nil)
            )

            let answer = await withCheckedContinuation { continuation in
                checker.checkIfResetNeeded { continuation.resume(returning: $0) }
            }

            #expect(answer == needsReset)
            // The checker drops the request when it goes away.
            withExtendedLifetime(checker) {}
        }
    }
#endif
