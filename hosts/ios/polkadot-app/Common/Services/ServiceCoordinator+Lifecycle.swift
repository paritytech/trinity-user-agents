import Foundation

protocol DashboardServicesCoordinating: AnyObject {
    @MainActor func startDurability() async -> Bool

    @MainActor func startInteractive()

    /// Leaves the durable engine running for an ongoing background run.
    @MainActor func stopInteractive()

    /// Also throttles coinage: the device transfer that follows a reset reads coin and voucher rows nothing
    /// may write meanwhile, and no transaction may start that only this installation could finish.
    @MainActor func stopAll()
}

extension ServiceCoordinator {
    @MainActor
    func startDurability() async -> Bool {
        if let durabilityStart {
            return await durabilityStart.value
        }

        let start = Task { await runDurabilityStart() }
        durabilityStart = start
        return await start.value
    }

    @MainActor
    func startInteractive() {
        guard interactiveStart == nil else { return }

        chatCoordinator.setup()
        chatExtensionsRegistry.discover()
        chatRequestCoordinator.setup()
        attachmentUploadService.setup()
        attachmentDownloadService.setup()
        notificationBadgeSyncService.setup()
        messageExpansionService.start()
        statementRenewalLoop.setup()
        stackNotices.setup()

        interactiveStart = Task { [self] in
            await ProductNotificationScheduler.shared.start()
            await chainStatusProvider.start()
            await signInHostCoordinator.setup()
            await setupDeviceSyncService()
            await setupDeviceTransferServices()

            guard await startDurability() else { return }

            // Recovering backup 1st
            await coinageTransferMonitor.setup()
            await w3sPaymentTracking.setup()
        }
    }

    @MainActor
    func stopInteractive() {
        // The tab bar is gone, and the funding events it read are not sent again.
        core.fundingService.dismissPendingRequests()

        guard let interactiveStart else { return }

        cancelInteractiveStart(interactiveStart)
        throttleSynchronousServices()
        Task { await throttleAsyncServices() }
    }

    /// One task per call: the interactive services settle before coinage, so nothing it throttles is still
    /// being driven. Runs even without an interactive start, since a headless boot can be reset too.
    @MainActor
    func stopAll() {
        isStopped = true
        interactiveStart.map(cancelInteractiveStart)
        core.fundingService.dismissPendingRequests()
        throttleSynchronousServices()
        durableTransactionEngine.txService.stop()

        // The core outlives this session, so the chat bots and the Pocket give
        // back the workers they hold there. The Pocket stops here
        // rather than in stopInteractive, because the Pocket is started once
        // when the coordinator is built and a coordinator kept alive by a
        // background run is started again when the dashboard returns.
        chatExtensionsRegistry.stop()
        pocket.stop()

        core.throttleCoinage { [self] in await throttleAsyncServices() }
    }
}

private extension ServiceCoordinator {
    @MainActor
    func cancelInteractiveStart(_ start: Task<Void, Never>) {
        start.cancel()
        interactiveStart = nil
    }

    @MainActor
    func throttleSynchronousServices() {
        chatCoordinator.throttle()
        chatRequestCoordinator.throttle()
        attachmentUploadService.throttle()
        attachmentDownloadService.throttle()
        notificationBadgeSyncService.throttle()
        statementRenewalLoop.throttle()
        stackNotices.throttle()

        messageExpansionService.stop()
    }

    func throttleAsyncServices() async {
        await deviceSyncService.throttle()
        await deviceTransferRequestListener.throttle()
        await activeInstallationService.throttle()
        await coinageTransferMonitor.throttle()
        await w3sPaymentTracking.throttle()
        await signInHostCoordinator.throttle()
    }

    @MainActor
    func runDurabilityStart() async -> Bool {
        let chainRegistry = ChainRegistryFacade.sharedRegistry
        let mainAssetId = AppConfig.Assets.mainAsset

        guard
            let chain = chainRegistry.getChain(for: mainAssetId.chainId),
            let asset = chain.asset(for: mainAssetId.assetId)
        else {
            assertionFailure()
            return false
        }

        // The coinage is shared, so the last coordinator's throttle must not land on this setup.
        await core.awaitCoinageThrottle()
        guard !isStopped else { return false }

        do {
            try await coinageService.setup(with: asset)
        } catch {
            logger.error("Coinage service setup failed: \(error)")
            return false
        }

        guard !isStopped else { return false }

        // After coinage setup, which releases uncommitted handoffs the first pass must not see.
        durableTransactionEngine.txService.start()
        return true
    }
}
