import Foundation
import PolkadotUI
import TrUAPIHost

protocol DeviceDetailsViewModelMaking {
    func makeViewModel(from host: PairedHost) -> DeviceDetailsViewLayout.ViewModel
}

final class DeviceDetailsViewModelFactory {
    private lazy var dateFormatter: DateFormatter = {
        let formatter = DateFormatter()
        formatter.dateStyle = .medium
        formatter.timeStyle = .none
        return formatter
    }()
}

extension DeviceDetailsViewModelFactory: DeviceDetailsViewModelMaking {
    func makeViewModel(from host: PairedHost) -> DeviceDetailsViewLayout.ViewModel {
        DeviceDetailsViewLayout.ViewModel(
            deviceValue: host.metadata.displayDeviceName,
            hostValue: host.metadata.displayHostName,
            addedValue: makeAddedValue(from: Date(timeIntervalSince1970: TimeInterval(host.pairedAt)))
        )
    }
}

private extension DeviceDetailsViewModelFactory {
    func makeAddedValue(from createdAt: Date) -> String {
        if Calendar.current.isDateInToday(createdAt) {
            return String(localized: .linkedDevicesDeviceDetailsToday)
        }

        if Calendar.current.isDateInYesterday(createdAt) {
            return String(localized: .linkedDevicesDeviceDetailsYesterday)
        }

        return dateFormatter.string(from: createdAt)
    }
}
