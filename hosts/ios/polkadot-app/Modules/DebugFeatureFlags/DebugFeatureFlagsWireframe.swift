import SwiftUI
import TrUAPIHost
import UIKitExt

@MainActor
final class DebugFeatureFlagsWireframe: DebugFeatureFlagsWireframeProtocol {
    func showValueEditor(
        _ edit: DebugFeatureFlagsValueEdit,
        from view: ControllerBackedProtocol?,
        onSave: @escaping (CoreRemoteConfigValue) -> Void
    ) {
        let editor = UIHostingController(rootView: DebugFeatureFlagsValueEditView(edit: edit, onSave: onSave))

        view?.controller.navigationController?.pushViewController(editor, animated: true)
    }
}
