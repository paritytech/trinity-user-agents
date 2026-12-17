import PolkadotUI
import SwiftUI

enum DebugFeatureFlagsViewModel {
    struct Content {
        var environment = ""
        var installationId: String?
        var flags: [RemoteConfigFlag] = []
    }

    static func makeSections(
        content: Content,
        onCopyInstallationId: @escaping () -> Void,
        onToggle: @escaping (RemoteConfigFlag, Bool) -> Void
    ) -> [SettingsViewLayout.Section] {
        [
            SettingsViewLayout.Section(
                id: "device",
                header: nil,
                items: [
                    DSMenuListItem(
                        id: "installationId",
                        title: "Installation ID",
                        description: content.installationId,
                        action: content.installationId.map { _ in onCopyInstallationId }
                    ),
                    DSMenuListItem(
                        id: "environment",
                        title: "Environment",
                        rightSlot: .labelOnly(content.environment)
                    )
                ]
            ),
            SettingsViewLayout.Section(
                id: "flags",
                header: content.flags.isEmpty ? "No on/off values in Remote Config" : "Restart the app after a change",
                items: content.flags.map { flag in
                    DSMenuListItem(
                        id: flag.key,
                        title: flag.key,
                        description: flag.override.map { _ in "Firebase value: \(flag.remoteValue)" },
                        rightSlot: .toggle(Binding(
                            get: { flag.value },
                            set: { onToggle(flag, $0) }
                        ))
                    )
                }
            )
        ]
    }
}
