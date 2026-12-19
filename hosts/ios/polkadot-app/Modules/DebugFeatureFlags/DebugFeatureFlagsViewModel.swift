import PolkadotUI
import SwiftUI
import TrUAPIHost

enum DebugFeatureFlagsViewModel {
    struct Content {
        var environment = ""
        var firebaseInstallationId: String?
        var flags: [CoreFlagState] = []
    }

    static func makeSections(
        content: Content,
        onCopyFirebaseInstallationId: @escaping () -> Void,
        onToggle: @escaping (CoreFlag, Bool) -> Void
    ) -> [SettingsViewLayout.Section] {
        [
            SettingsViewLayout.Section(
                id: "device",
                header: nil,
                items: [
                    DSMenuListItem(
                        id: "firebaseInstallationId",
                        title: "Firebase installation ID",
                        description: content.firebaseInstallationId,
                        action: content.firebaseInstallationId.map { _ in onCopyFirebaseInstallationId }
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
                header: content.flags.isEmpty
                    ? "The core flag store did not open"
                    : "Restart the app if a change does not show",
                items: content.flags.map { flag in
                    DSMenuListItem(
                        id: flag.key,
                        title: flag.key,
                        description: firebaseValue(under: flag),
                        rightSlot: .toggle(Binding(
                            get: { flag.enabled },
                            set: { onToggle(flag.flag, $0) }
                        ))
                    )
                }
            )
        ]
    }
}

private extension DebugFeatureFlagsViewModel {
    /// What Firebase holds for a flag whose override hides it.
    static func firebaseValue(under flag: CoreFlagState) -> String? {
        guard flag.overrideEnabled != nil else { return nil }

        return flag.remoteEnabled.map { "Firebase value: \($0)" } ?? "Not in Firebase"
    }
}
