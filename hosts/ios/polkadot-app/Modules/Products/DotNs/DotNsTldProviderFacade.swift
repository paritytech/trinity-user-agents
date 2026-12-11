import Products

/// The TLD of the stack this build bundles, which the runtime runs on too.
struct BundledStackTldProvider: DotNsTldProviding {
    func currentTld() -> String? {
        TrUAPIBundledStack.opened?.tld()
    }
}

enum DotNsTldProviderFacade {
    static let shared: DotNsTldProviding = BundledStackTldProvider()
}
