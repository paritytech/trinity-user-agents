import Foundation
import SwiftUI
import TrUAPIHost
import UIKit

/// What the funding flows need from the app around them.
@MainActor
protocol FundingOverlayEnvironment: FundingFlowEnvironment {
    /// Presents over whatever is on screen once it has settled; `onDrop`
    /// runs instead when it cannot be shown.
    func present(_ controller: UIViewController, onDrop: @escaping @MainActor () -> Void)
    /// The provider product's page at `route`, as the app shows products.
    func providerPage(providerId: ProductId, route: String, title: String) -> UIViewController?
    /// A passing error notice over whatever is on screen.
    func showNotice(_ message: String)
}

/// Opens the funding screens: a session's flow, the session lists, and an
/// ended session's detail.
@MainActor
protocol FundingFlowRouting: AnyObject {
    /// Shows the flow for a session the core opened.
    func present(_ entry: FundingEntry)
    /// Shows a session again: one in flight on its progress screen, an ended
    /// one on its detail screen.
    func reopen(entryId: String)
    func showPending(direction: FundingDirection)
    func showHistory()
    /// Opens a new session in `direction`.
    func startOver(direction: FundingDirection)
    /// The session's progress: on its open flow, or the session shown again.
    func showProgress(entryId: String)
}

@MainActor
final class FundingFlowRouter: FundingFlowRouting {
    private let service: FundingServiceProtocol
    private let environment: FundingOverlayEnvironment
    private let tracker: FundingFlowTracking
    private let logger: LoggerProtocol
    private var flows: [String: FundingFlowWireframe] = [:]

    init(
        service: FundingServiceProtocol,
        environment: FundingOverlayEnvironment,
        tracker: FundingFlowTracking,
        logger: LoggerProtocol
    ) {
        self.service = service
        self.environment = environment
        self.tracker = tracker
        self.logger = logger
    }

    func present(_ entry: FundingEntry) {
        show(entry, on: .amount)
    }

    func reopen(entryId: String) {
        guard flows[entryId] == nil else { return }

        Task {
            guard let entry = await current(entryId) else { return }
            if entry.hasEnded {
                showEnded(entry)
            } else if entry.hasStarted {
                show(entry, on: .progress, pushing: screensOverProgress(of: entry))
            }
        }
    }

    func showPending(direction: FundingDirection) {
        showList(.pending(direction))
    }

    func showHistory() {
        showList(.history)
    }

    func startOver(direction: FundingDirection) {
        Task { [service, logger] in
            do {
                try await service.open(direction, amount: nil)
            } catch {
                logger.error("[funding] starting over failed: \(error)")
            }
        }
    }

    func showProgress(entryId: String) {
        if let flow = flows[entryId] {
            flow.showProgress()
        } else {
            reopen(entryId: entryId)
        }
    }
}

extension FundingFlowRouter: FundingToastPresentable {}

private extension FundingFlowRouter {
    func show(_ entry: FundingEntry, on root: FundingFlowScreen, pushing pushed: [FundingFlowScreen] = []) {
        let flowState = FundingFlowState(
            entry: entry,
            cashInfo: environment.cashInfo,
            branding: environment.branding,
            iconLoader: environment.iconLoader
        )
        flowState.onClose = { [weak self] in
            self?.flows[entry.id] = nil
            self?.tracker.flowClosed(entryId: entry.id)
        }
        flowState.onHistory = { [weak self] in self?.showHistory() }
        flowState.onStartOver = { [weak self] direction in self?.startOver(direction: direction) }
        let flow = FundingFlowWireframe(
            flowState: flowState,
            service: service,
            environment: environment,
            viewModelFactory: makeViewModelFactory()
        )
        flows[entry.id] = flow

        tracker.flowOpened(entryId: entry.id)
        environment.present(flow.makeSheet(root, pushing: pushed)) { flow.close() }
    }

    /// What a session left running shows over its progress: the crypto
    /// deposit while the funds have not been seen.
    func screensOverProgress(of entry: FundingEntry) -> [FundingFlowScreen] {
        let paysByDeposit = entry.direction == .in && entry.session?.choice?.rail == .crypto
        return paysByDeposit && !entry.hasReached(.received) ? [.deposit] : []
    }

    /// An ended session, drawn from its summary in the core's history.
    func showEnded(_ entry: FundingEntry) {
        guard let ended = entry.ended else { return }

        let viewModel = makeViewModelFactory().makeEndedViewModel(for: ended)
        let screen = UIHostingController(rootView: FundingEndedSheetView(
            ended: ended,
            viewModel: viewModel,
            branding: environment.branding
        ))
        screen.navigationItem.title = viewModel.title
        let sheet = AppNavigationController.pageSheet(root: screen, background: .bgSurfaceContainer)
        screen.rootView.onClose = { [weak sheet] in sheet?.dismissIfPresented {} }
        screen.rootView.onStartOver = { [weak self, weak sheet] in
            sheet?.dismissIfPresented { self?.startOver(direction: entry.direction) }
        }
        screen.rootView.onCopy = { [weak self] in self?.showCopied() }
        screen.rootView.onShown = { [service] in
            Task { await service.acknowledge(entry.id) }
        }
        environment.present(sheet) {}
    }

    func showList(_ mode: FundingActivityMode) {
        let sheet = FundingActivityViewFactory.createView(
            mode: mode,
            viewModelFactory: makeViewModelFactory(),
            service: service,
            router: self
        )
        environment.present(sheet) {}
    }

    func makeViewModelFactory() -> FundingViewModelFactoryProtocol {
        FundingViewModelFactory(cashInfo: environment.cashInfo, cashSymbol: environment.cashSymbol)
    }

    func current(_ entryId: String) async -> FundingEntry? {
        var states = service.subscribeEntryState(entryId).makeAsyncIterator()
        return try? await states.next()
    }
}
