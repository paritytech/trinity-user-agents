import PolkadotUI
import TrUAPIHost
import UIKitExt

protocol DebugFeatureFlagsViewProtocol: ControllerBackedProtocol {
    func applyContent(_ sections: [SettingsViewLayout.Section])
}

@MainActor
protocol DebugFeatureFlagsPresenterProtocol: AnyObject {
    func setup()
    func search(_ query: String)
}

protocol DebugFeatureFlagsInteractorInputProtocol: AnyObject {
    func setup()
    func save(value: CoreRemoteConfigValue, for key: CoreRemoteConfig)
    func clearOverrides()
}

@MainActor
protocol DebugFeatureFlagsInteractorOutputProtocol: AnyObject {
    func didReceive(environment: String)
    func didReceive(firebaseInstallationId: String)
    func didReceive(states: [CoreRemoteConfigState])
}

@MainActor
protocol DebugFeatureFlagsWireframeProtocol: AnyObject, CommonCopyPresentable, AlertPresentable {
    func showValueEditor(
        _ edit: DebugFeatureFlagsValueEdit,
        from view: ControllerBackedProtocol?,
        onSave: @escaping (CoreRemoteConfigValue) -> Void
    )
}
