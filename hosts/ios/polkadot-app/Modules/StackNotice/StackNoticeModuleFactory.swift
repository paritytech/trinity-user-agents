import FoundationExt
import TrUAPIHost

struct StackNoticeModule {
    let presenter: StackNoticePresenter
    let statuses: StackStatusReceiving
}

@MainActor
enum StackNoticeModuleFactory {
    static func createModule() -> StackNoticeModule {
        let interactor = StackNoticeInteractor(appStateStreamFactory: ApplicationStateStreamFactory())
        let presenter = StackNoticePresenter(
            wireframe: StackNoticeWireframe(application: .shared),
            interactor: interactor,
            tracker: StackNoticeTracker(audience: .ofThisBuild)
        )
        interactor.presenter = presenter

        return StackNoticeModule(presenter: presenter, statuses: interactor)
    }
}

private extension StackNoticeAudience {
    /// Testnet builds are run by testers, release builds by users.
    static var ofThisBuild: StackNoticeAudience {
        #if TESTNET_FEATURE
            .testers
        #else
            .users
        #endif
    }
}
