import Foundation
import Keystore_iOS
import Testing
import TrUAPIHost

@testable import polkadot_app

/// The build's own config with imports on, over the real core, so links and storage names are the core's.
@MainActor
@Suite(.timeLimit(.minutes(1)))
final class StackImportInteractorTests {
    private let link = makeStackLink()
    private let settings = InMemorySettingsManager()
    private let notifications = MockUserNotificationService()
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
        #expect(!hasFiles)

        #expect(try interactor.confirm())
        #expect(settings.string(for: .importedStackLink) == link)
        #expect(try settings.stackPick(running: bundled.importing(link)) == .running(name: "Fork"))
        // Where the next launch opens the stack's stored copy.
        #expect(try StubStackImporter.hasFile(in: TrUAPIHostRuntimeProvider.coreDatabaseDirectory(stack: storage)))
        #expect(try !interactor.confirm())
    }

    @Test("a switch in either direction cancels the reminders", arguments: [true, false])
    func switchingCancelsReminders(isReturning: Bool) async throws {
        let interactor = isReturning
            ? makeInteractor(running: bundled.importing(link), importer: StubStackImporter { .bundled })
            : makeInteractor()
        notifications.simulateScheduled("reminder")
        let key = SettingsKey.productGameReminders.rawValue
        let imported = StackSettingsManager(settingsManager: settings, stack: storage)
        let (old, new): (SettingsManagerProtocol, SettingsManagerProtocol) =
            isReturning ? (imported, settings) : (settings, imported)
        old.set(value: "old", for: key)
        new.set(value: "new", for: key)
        try interactor.importStack(link: isReturning ? bundledLink : link)
        await presenter.waitForEvent()
        #expect(notifications.scheduledIdentifiers == ["reminder"])

        #expect(try interactor.confirm())

        #expect(notifications.scheduledIdentifiers == [])
        #expect([old.string(for: key), new.string(for: key)] == [nil, "new"])
    }

    @Test("a declined switch keeps the reminders")
    func decliningKeepsReminders() async {
        let interactor = makeInteractor()
        notifications.simulateScheduled("reminder")
        interactor.importStack(link: link)
        await presenter.waitForEvent()

        interactor.decline()

        #expect(notifications.scheduledIdentifiers == ["reminder"])
    }

    @Test("declining a stack imported for the first time deletes what the import stored")
    func decliningANewStack() async throws {
        let importer = StubStackImporter { .fork }
        let interactor = makeInteractor(importer: importer)
        interactor.importStack(link: link)
        await presenter.waitForEvent()
        #expect(importer.hasFiles(ofImport: 0))

        interactor.decline()

        #expect(try !interactor.confirm())
        #expect(!importer.hasFiles(ofImport: 0))
        #expect(!hasFiles)
        #expect(settings.string(for: .importedStackLink) == nil)
    }

    /// The next launch would find nothing at the link, so the app must not pick it.
    @Test("a stack whose files cannot be moved into place is not picked")
    func failingToKeepTheFiles() async throws {
        let interactor = makeInteractor()
        interactor.importStack(link: link)
        await presenter.waitForEvent()
        try makeFiles()

        #expect(throws: CocoaError.self) { try interactor.confirm() }
        #expect(settings.string(for: .importedStackLink) == nil)

        interactor.decline()
    }

    /// Its directory holds the chats and coins the person has there.
    @Test("declining a stack the person already used keeps its data")
    func decliningAKnownStack() async throws {
        try makeFiles()
        let interactor = makeInteractor()
        interactor.importStack(link: link)
        await presenter.waitForEvent()

        interactor.decline()

        #expect(hasFiles)
    }

    @Test("failing to import a stack the person already used keeps its data")
    func failingToImportAKnownStack() async throws {
        try makeFiles()
        let importer = StubStackImporter { throw StackImportError.Expired(renewal: .unreachable) }
        let failing = makeInteractor(importer: importer)
        failing.importStack(link: link)
        await presenter.waitForEvent()

        #expect(presenter.events == [.failure])
        #expect(hasFiles)
    }

    @Test("a failed first import leaves nothing behind")
    func failingToImportANewStack() async {
        let importer = StubStackImporter { throw StackImportError.Expired(renewal: .unreachable) }
        let failing = makeInteractor(importer: importer)
        failing.importStack(link: link)
        await presenter.waitForEvent()

        #expect(presenter.events == [.failure])
        #expect(!importer.hasFiles(ofImport: 0))
        #expect(!hasFiles)
    }

    /// The core goes on with an import the person cancelled, for over a minute when the stack's servers don't answer.
    @Test("a cancelled import neither holds up the next one of the same stack nor touches its files")
    func cancelling() async throws {
        let started = AsyncStream<Void>.makeStream()
        let answer = AsyncStream<Void>.makeStream()
        var isFirst = true
        let importer = StubStackImporter {
            guard isFirst else { return .fork }
            isFirst = false
            started.continuation.finish()
            // Unlike a `for await` here, a task of its own does not end when the import is cancelled.
            await Task { for await _ in answer.stream {} }.value
            return .bundled
        }
        let interactor = makeInteractor(importer: importer)
        interactor.importStack(link: link)
        for await _ in started.stream {}
        #expect(importer.hasFiles(ofImport: 0))

        interactor.importStack(link: link)
        await presenter.waitForEvent()
        answer.continuation.finish()
        while importer.hasFiles(ofImport: 0) {
            try Task.checkCancellation()
            await Task.yield()
        }

        #expect(presenter.events == [.offer(.fork)])
        #expect(importer.hasFiles(ofImport: 1))

        interactor.decline()
    }

    @Test("a link to the build's own stack returns an app that runs an imported one to it")
    func returningToTheBundledStack() async throws {
        settings.pickImportedStack(link: link, name: "Fork")
        let interactor = makeInteractor(running: bundled.importing(link), importer: StubStackImporter { .bundled })
        try interactor.importStack(link: bundledLink)
        await presenter.waitForEvent()
        #expect(presenter.events == [.offer(.bundled)])

        #expect(try interactor.confirm())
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
    func openingTheRunningStack() async throws {
        settings.pickImportedStack(link: link, name: "Fork")
        let interactor = makeInteractor(running: bundled.importing(link))
        interactor.importStack(link: link)
        await presenter.waitForEvent()

        #expect(try !interactor.confirm())
        #expect(presenter.events == [.runningStack])
        #expect(settings.string(for: .importedStackLink) == link)
    }

    /// The app would go on asking the old address, where the publisher releases nothing any more.
    @Test("the running stack is offered again when its link names a new address")
    func followingTheRunningStack() async throws {
        let moved = try makeMovedStackLinks()
        let running = bundled.importing(moved.old)
        let directory = try running.storage().applicationSupportDirectory
        defer { try? FileManager.default.removeItem(at: directory) }
        settings.pickImportedStack(link: moved.old, name: "Fork")
        notifications.simulateScheduled("reminder")
        let interactor = makeInteractor(running: running)
        interactor.importStack(link: moved.new)
        await presenter.waitForEvent()
        #expect(presenter.events == [.newAddress(.fork)])

        #expect(try interactor.confirm())
        #expect(settings.string(for: .importedStackLink) == moved.new)
        #expect(try settings.stackPick(running: running) == .running(name: "Fork"))
        // The app stays on the stack they belong to.
        #expect(notifications.scheduledIdentifiers == ["reminder"])
    }

    @Test("declining the running stack's new address keeps the app on the stack")
    func decliningTheNewAddress() async throws {
        let moved = try makeMovedStackLinks()
        settings.pickImportedStack(link: moved.old, name: "Fork")
        let interactor = makeInteractor(running: bundled.importing(moved.old))
        interactor.importStack(link: moved.new)
        await presenter.waitForEvent()

        interactor.decline()

        #expect(settings.string(for: .importedStackLink) == moved.old)
    }

    /// The import renewed the copy the stack opens from, so the next launch would switch to a stack the person
    /// declined.
    @Test("declining a picked stack that did not open drops the pick")
    func decliningAStackThatDidNotOpen() async throws {
        settings.pickImportedStack(link: link, name: "Fork")
        let interactor = makeInteractor()
        interactor.importStack(link: link)
        await presenter.waitForEvent()

        interactor.decline()

        #expect(try settings.stackPick(running: bundled) == .bundled)
    }

    /// The core goes on with the import and stores the copy.
    @Test("cancelling the import of a picked stack that did not open drops the pick")
    func cancellingAStackThatDidNotOpen() throws {
        settings.pickImportedStack(link: link, name: "Fork")
        let interactor = makeInteractor()
        interactor.importStack(link: link)

        interactor.decline()

        #expect(try settings.stackPick(running: bundled) == .bundled)
    }

    /// The person did not decline the stack. A product or a web page can open the other link.
    @Test("another link keeps a picked stack that did not open")
    func openingAnotherLink() async throws {
        settings.pickImportedStack(link: link, name: "Fork")
        let interactor = makeInteractor()
        interactor.importStack(link: link)
        await presenter.waitForEvent()

        interactor.importStack(link: makeStackLink())
        interactor.decline()

        #expect(try settings.stackPick(running: bundled) == .notOpened(name: "Fork"))
    }

    @Test("declining another stack keeps the pick")
    func decliningAnotherStack() async throws {
        let pickedLink = makeStackLink()
        settings.pickImportedStack(link: pickedLink, name: "Fork")
        let interactor = makeInteractor()
        interactor.importStack(link: link)
        await presenter.waitForEvent()

        interactor.decline()

        #expect(settings.string(for: .importedStackLink) == pickedLink)
    }

    /// The person did not decline it, and the next launch may open it.
    @Test("a failed import keeps the pick")
    func failingToImportAStackThatDidNotOpen() async throws {
        settings.pickImportedStack(link: link, name: "Fork")
        let interactor = makeInteractor(importer: StubStackImporter {
            throw StackImportError.Expired(renewal: .unreachable)
        })
        interactor.importStack(link: link)
        await presenter.waitForEvent()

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
        importer: StubStackImporter = StubStackImporter { .fork }
    ) -> StackImportInteractor {
        let interactor = StackImportInteractor(
            running: .success(running ?? bundled),
            importer: importer,
            settings: settings,
            reminders: StackReminderCanceller(
                notificationService: notifications,
                alarms: nil,
                settings: settings,
                logger: StubLogger()
            ),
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
