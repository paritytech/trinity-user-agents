import Foundation
import IssueMonitoring

struct DeviceTransferReceiverModuleSettings {
    var clock: any Clock<Duration> = ContinuousClock()
    var setupDiagnostic: IssueDiagnostic = NoopIssueDiagnostic()
}

/// Builds the core and the transfer services when the screen opens; the services live as long as the screen, the core
/// until this phone is active, because the dashboard builds its own over the same database.
final class DeviceTransferReceiverInteractor {
    weak var presenter: DeviceTransferReceiverInteractorOutputProtocol?

    private let coreFactory: DeviceTransferReceiverCoreMaking
    private let servicesFactory: DeviceTransferReceiverServicesMaking
    private let statusStore: InstallationStatusStoring
    private let screenSleep: OperatingSystemMediating
    private let settings: DeviceTransferReceiverModuleSettings
    private let logger: LoggerProtocol
    private var coreBuild: Task<DeviceTransferCore, Error>?
    private var core: DeviceTransferCore?
    private var services: DeviceTransferReceiverServices?
    private var statesTask: Task<Void, Never>?
    private var waitTimerTask: Task<Void, Never>?

    init(
        coreFactory: DeviceTransferReceiverCoreMaking,
        servicesFactory: DeviceTransferReceiverServicesMaking,
        statusStore: InstallationStatusStoring,
        screenSleep: OperatingSystemMediating,
        settings: DeviceTransferReceiverModuleSettings = DeviceTransferReceiverModuleSettings(),
        logger: LoggerProtocol
    ) {
        self.coreFactory = coreFactory
        self.servicesFactory = servicesFactory
        self.statusStore = statusStore
        self.screenSleep = screenSleep
        self.settings = settings
        self.logger = logger
    }

    deinit {
        statesTask?.cancel()
        waitTimerTask?.cancel()
        core?.release()
        let services = services
        Task {
            await services?.coordinator.cancel()
            await services?.installationService.throttle()
        }
    }
}

extension DeviceTransferReceiverInteractor: DeviceTransferReceiverInteractorInputProtocol {
    func setup() {
        presenter?.didReceive(oldPhone: statusStore.oldPhone)

        Task { [weak self] in _ = await self?.makeServicesOrShowFailure() }
    }

    /// Try again also rebuilds services that couldn't be built when the screen opened.
    func startTransfer() {
        Task { [weak self] in
            guard let services = await self?.makeServicesOrShowFailure() else { return }
            await services.coordinator.start(configuration: services.discoveryConfiguration)
        }
    }

    func cancelTransfer() {
        guard let services else { return }
        Task { await services.coordinator.cancel() }
    }

    func activateWithoutTransfer() {
        Task { [weak self, logger] in
            guard let services = await self?.makeServicesIfNeeded() else {
                self?.presenter?.didFailActivation()
                return
            }

            do {
                try await services.coordinator.activateWithoutTransfer()
                self?.core?.release()
                self?.presenter?.didActivateWithoutTransfer()
            } catch {
                logger.error("Activation without transfer failed: \(error)")
                self?.presenter?.didFailActivation()
            }
        }
    }
}

@MainActor
private extension DeviceTransferReceiverInteractor {
    func makeServicesOrShowFailure() async -> DeviceTransferReceiverServices? {
        let services = await makeServicesIfNeeded()
        if services == nil {
            presenter?.didReceive(state: .failed(.failed))
        }
        return services
    }

    func makeServicesIfNeeded() async -> DeviceTransferReceiverServices? {
        do {
            let core = try await makeCoreIfNeeded()
            return try services ?? makeServices(core: core)
        } catch {
            logger.error("Device transfer services can't be built: \(error)")
            settings.setupDiagnostic.recordFailure(for: "receiver", error: error, counters: [:])
            return nil
        }
    }

    /// Only a failed build is repeated, because two cores must never run over one database.
    func makeCoreIfNeeded() async throws -> DeviceTransferCore {
        let build = coreBuild ?? Task { [coreFactory] in try await coreFactory.makeReceiverCore() }
        coreBuild = build

        do {
            let core = try await build.value
            self.core = core
            return core
        } catch {
            if coreBuild == build {
                coreBuild = nil
            }
            throw error
        }
    }

    func makeServices(core: DeviceTransferCore) throws -> DeviceTransferReceiverServices {
        let services = try servicesFactory.makeReceiverServices(core: core)
        self.services = services
        follow(services)
        return services
    }

    func follow(_ services: DeviceTransferReceiverServices) {
        statesTask = Task { [weak self, logger] in
            await services.installationService.setup(configuration: services.installationConfiguration)

            do {
                for try await state in await services.coordinator.states {
                    self?.handle(state)
                }
            } catch {
                logger.error("Device transfer state stream failed: \(error)")
            }
        }
    }
}

private extension DeviceTransferReceiverInteractor {
    /// How long the old phone gets to answer before activating without it is offered.
    static let oldPhoneAnswerDelay: Duration = .seconds(5)

    @MainActor
    func handle(_ state: DeviceTransferState) {
        updateWaitTimer(for: state)
        updateScreenSleep(for: state)
        if state == .completed {
            core?.release()
        }
        presenter?.didReceive(state: state)
    }

    @MainActor
    func updateWaitTimer(for state: DeviceTransferState) {
        guard case .waitingForSender = state else {
            waitTimerTask?.cancel()
            waitTimerTask = nil
            return
        }
        guard waitTimerTask == nil else { return }

        waitTimerTask = Task { [weak self, clock = settings.clock] in
            guard await (try? clock.sleep(for: Self.oldPhoneAnswerDelay)) != nil else { return }
            self?.presenter?.didWaitTooLongForOldPhone()
        }
    }

    /// The run pauses when the phone locks, so the screen stays on while one is in progress.
    @MainActor
    func updateScreenSleep(for state: DeviceTransferState) {
        if state.isRunning {
            screenSleep.disableScreenSleep()
        } else if state != .idle {
            screenSleep.enableScreenSleep()
        }
    }
}

private extension InstallationStatusStoring {
    var oldPhone: ActiveInstallation? {
        guard case let .inactive(installation) = status else { return nil }
        return installation
    }
}
