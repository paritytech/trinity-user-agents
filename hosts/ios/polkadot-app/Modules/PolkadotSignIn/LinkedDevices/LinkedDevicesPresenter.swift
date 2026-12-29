import Foundation
import PolkadotUI
import SubstrateSdk
import TrUAPIHost

final class LinkedDevicesPresenter {
    weak var view: LinkedDevicesViewProtocol?

    private let interactor: LinkedDevicesInteractorInputProtocol
    private let wireframe: LinkedDevicesWireframeProtocol

    private var hosts = [PairedHost]()

    init(
        interactor: LinkedDevicesInteractorInputProtocol,
        wireframe: LinkedDevicesWireframeProtocol
    ) {
        self.interactor = interactor
        self.wireframe = wireframe
    }
}

extension LinkedDevicesPresenter: LinkedDevicesPresenterProtocol {
    func setup() {
        interactor.setup()
        provideViewModel()
    }

    func selectDevice(at index: Int) {
        guard index < hosts.count else { return }
        wireframe.showDeviceDetails(from: view, host: hosts[index])
    }

    func scanQRCode() {
        wireframe.showURLScan(
            from: view,
            delegate: self,
            initialMessage: String(localized: .linkedDevicesScanQRInstruction)
        )
    }

    func howItWorks() {
        // TODO: Navigate to how it works
    }
}

extension LinkedDevicesPresenter: URLScanDelegate {
    func urlScanDidReceiveResult(_ url: URL) {
        wireframe.completeOpeningURL(from: view, url: url)
    }
}

extension LinkedDevicesPresenter: LinkedDevicesInteractorOutputProtocol {
    func didReceiveHosts(_ hosts: [PairedHost]) {
        self.hosts = hosts.sorted { $0.pairedAt > $1.pairedAt }
        provideViewModel()
    }
}

private extension LinkedDevicesPresenter {
    func provideViewModel() {
        if hosts.isEmpty {
            provideEmptyViewModel()
        } else {
            provideDevicesViewModel()
        }
    }

    func provideEmptyViewModel() {
        let emptyModel = LinkedDevicesViewLayout.EmptyViewModel(
            title: String(localized: .linkedDevicesEmptyTitle),
            subtitle: String(localized: .linkedDevicesEmptySubtitle),
            scanButtonTitle: String(localized: .linkedDevicesEmptyScanButton),
            footerText: String(localized: .linkedDevicesEmptyFooter),
            howItWorksTitle: String(localized: .linkedDevicesEmptyHowItWorks)
        )
        view?.didReceive(viewModel: .empty(emptyModel))
    }

    func provideDevicesViewModel() {
        let items = hosts.map { host in
            LinkedDevicesViewLayout.DeviceItem(
                id: host.peer.statementAccountId.toHex(),
                icon: nil,
                name: host.metadata.displayDeviceName,
                subtitle: host.metadata.displayHostName
            )
        }

        let sectionHeader = LinkedDevicesViewLayout.DeviceSectionHeader(
            title: String(localized: .linkedDevicesSectionTitle),
            count: String(localized: .linkedDevicesSectionCount(hosts.count))
        )

        let devicesModel = LinkedDevicesViewLayout.DevicesViewModel(
            sectionHeader: sectionHeader,
            items: items
        )
        view?.didReceive(viewModel: .devices(devicesModel))
    }
}
