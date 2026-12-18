import PolkadotUI
import UIKitExt

protocol DebugFeatureFlagsViewProtocol: ControllerBackedProtocol {
    func applyContent(_ sections: [SettingsViewLayout.Section])
}

@MainActor
protocol DebugFeatureFlagsPresenterProtocol: AnyObject {
    func setup()
}

protocol DebugFeatureFlagsInteractorInputProtocol: AnyObject {
    func setup()
    func save(value: Bool, for flag: RemoteConfigFlag)
}

@MainActor
protocol DebugFeatureFlagsInteractorOutputProtocol: AnyObject {
    func didReceive(environment: String)
    func didReceive(firebaseInstallationId: String)
    func didReceive(flags: [RemoteConfigFlag])
}

@MainActor
protocol DebugFeatureFlagsWireframeProtocol: AnyObject, CommonCopyPresentable {}
