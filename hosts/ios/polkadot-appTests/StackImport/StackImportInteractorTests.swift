import Foundation
import Keystore_iOS
import Testing
import TrUAPIHost

@testable import polkadot_app

/// The build's own config with imports on, over the real core, so links and storage names are the core's.
@MainActor
final class StackImportInteractorTests {
    private let link = makeStackLink()
    private let settings = InMemorySettingsManager()
    private let presenter = RecordingStackImportPresenter()
    private let bundled: BundledStack
    private let storage: StackStorage

    init() throws {
        bundled = try TrUAPIBundledStack.load()
        storage = try bundled.importing(link).storage()
    }

    deinit {
        try? FileManager.default.removeItem(at: storage.applicationSupportDirectory)
    }

    @Test("a confirmed stack is picked for the next launch")
    func confirming() async throws {
        let interactor = makeInteractor()
        interactor.importStack(link: link)
        await presenter.waitForEvent()
        #expect(presenter.events == [.offer(.fork)])
        #expect(try settings.stackPick(running: bundled) == .bundled)

        #expect(interactor.confirm())
        #expect(settings.string(for: .importedStackLink) == link)
        #expect(try settings.stackPick(running: bundled.importing(link)) == .running(name: "Fork"))
        #expect(hasFiles)
    }

    @Test("declining a stack imported for the first time deletes what the import stored")
    func decliningANewStack() async {
        let interactor = makeInteractor()
        interactor.importStack(link: link)
        await presenter.waitForEvent()

        interactor.cancel()

        #expect(!interactor.confirm())
        #expect(!hasFiles)
        #expect(settings.string(for: .importedStackLink) == nil)
    }

    /// Its directory holds the chats and coins the person has there.
    @Test("declining a stack the person already used keeps its data")
    func decliningAKnownStack() async throws {
        try makeFiles()
        let interactor = makeInteractor()
        interactor.importStack(link: link)
        await presenter.waitForEvent()

        interactor.cancel()

        #expect(hasFiles)
    }

    @Test("failing to import a stack the person already used keeps its data")
    func failingToImportAKnownStack() async throws {
        try makeFiles()
        let failing = makeInteractor { throw StackImportError.Expired }
        failing.importStack(link: link)
        await presenter.waitForEvent()

        #expect(presenter.events == [.failure])
        #expect(hasFiles)
    }

    @Test("a failed first import leaves nothing behind")
    func failingToImportANewStack() async {
        let failing = makeInteractor { throw StackImportError.Expired }
        failing.importStack(link: link)
        await presenter.waitForEvent()

        #expect(presenter.events == [.failure])
        #expect(!hasFiles)
    }

    /// The core goes on with an import the person cancelled, so its answer must neither show a prompt nor leave files.
    @Test("a cancelled import offers nothing once the core returns")
    func cancelling() async {
        let started = AsyncStream<Void>.makeStream()
        let answer = AsyncStream<Void>.makeStream()
        let interactor = makeInteractor {
            started.continuation.finish()
            // Unlike a `for await` here, a task of its own does not end when the import is cancelled.
            await Task { for await _ in answer.stream {} }.value
            return .fork
        }
        interactor.importStack(link: link)
        for await _ in started.stream {}
        #expect(hasFiles)

        interactor.cancel()
        answer.continuation.finish()
        // The next import starts once the cancelled one has ended.
        interactor.importStack(link: "not a stack link")
        await presenter.waitForEvent()

        #expect(presenter.events == [.failure])
        #expect(!hasFiles)
    }

    @Test("a link to the build's own stack returns an app that runs an imported one to it")
    func returningToTheBundledStack() async throws {
        settings.pickImportedStack(link: link, name: "Fork")
        let interactor = makeInteractor(running: bundled.importing(link)) { .bundled }
        try interactor.importStack(link: bundledLink)
        await presenter.waitForEvent()
        #expect(presenter.events == [.offer(.bundled)])

        #expect(interactor.confirm())
        #expect(settings.string(for: .importedStackLink) == nil)
        #expect(settings.string(for: .importedStackName) == nil)
    }

    @Test("a link to the build's own stack drops a picked stack that did not open")
    func returningFromAStackThatDidNotOpen() async throws {
        settings.pickImportedStack(link: link, name: "Fork")
        let interactor = makeInteractor()
        try interactor.importStack(link: bundledLink)
        await presenter.waitForEvent()

        #expect(presenter.events == [.runningStack])
        #expect(try settings.stackPick(running: bundled) == .bundled)
    }

    @Test("a link to the stack the app runs changes nothing")
    func openingTheRunningStack() async {
        settings.pickImportedStack(link: link, name: "Fork")
        let interactor = makeInteractor(running: bundled.importing(link))
        interactor.importStack(link: link)
        await presenter.waitForEvent()

        #expect(!interactor.confirm())
        #expect(presenter.events == [.runningStack])
        #expect(settings.string(for: .importedStackLink) == link)
    }

    /// For instance after the app was restored to a new phone, whose backup leaves out the stack's stored copy.
    @Test("the app says so when it runs its own stack because the picked one did not open")
    func pickThatDidNotOpen() throws {
        settings.pickImportedStack(link: link, name: "Fork")

        #expect(try settings.stackPick(running: bundled) == .notOpened(name: "Fork"))
    }

    /// The app runs its own stack then too, so it has to say so.
    @Test("the app says so when the core no longer reads the picked link")
    func pickThatNoLongerReads() throws {
        settings.pickImportedStack(link: "not a stack link", name: "Fork")

        #expect(try settings.stackPick(running: bundled) == .notOpened(name: "Fork"))
    }

    /// The app then runs what the person picked, so it must not say that the stack did not open.
    @Test("a picked stack that an update made the build's own is no longer an imported one")
    func pickThatBecameTheBundledStack() throws {
        try settings.pickImportedStack(link: bundledLink, name: "Fork")

        #expect(try settings.stackPick(running: bundled) == .bundled)
    }
}

private extension StackImportInteractorTests {
    var hasFiles: Bool {
        FileManager.default.fileExists(atPath: storage.applicationSupportDirectory.path)
    }

    func makeFiles() throws {
        try FileManager.default.createDirectory(
            at: storage.applicationSupportDirectory,
            withIntermediateDirectories: true
        )
    }

    var bundledLink: String {
        get throws {
            let config = try JSONSerialization.jsonObject(with: bundled.config) as? [String: Any]
            return try #require(config?["link"] as? String)
        }
    }

    func makeInteractor(
        running: BundledStack? = nil,
        importStack: @escaping () async throws -> StackImport = { .fork }
    ) -> StackImportInteractor {
        let interactor = StackImportInteractor(
            running: .success(running ?? bundled),
            importer: StubStackImporter(answer: importStack),
            settings: settings,
            logger: StubLogger()
        )
        interactor.presenter = presenter
        return interactor
    }
}

private extension StackImport {
    static let fork = StackImport.imported(prompt: StackImportPrompt(
        name: "Fork",
        unsigned: true,
        localUnencrypted: false,
        sharesBundledTld: true
    ))
}
