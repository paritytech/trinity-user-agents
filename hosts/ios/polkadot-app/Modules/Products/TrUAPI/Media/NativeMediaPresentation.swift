import UIKit
import WebKit
import WebRTC
import TrUAPIHost
import ReplayKit
import Metal
import AVFoundation
import SubstrateSdk

@MainActor
final class NativeMediaPresentation {
    private final class ControlWindow: UIWindow {
        override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
            let hit = super.hitTest(point, with: event)
            return hit === rootViewController?.view ? nil : hit
        }
    }

    let productId: String
    var onEnd: (() -> Void)?
    var onScreenStop: (() -> Void)?
    var onAudioActivation: ((Bool) -> Void)?
    var onMute: ((Bool) -> Void)?
    private var window: UIWindow?
    private var bar: UIStackView?
    private let callKitManager: VoIPCallKitManaging
    private var callId: UUID?
    private var alert: UIAlertController?
    private var decision: CheckedContinuation<Bool, Error>?
    private var picker: UIViewController?

    init(productId: String, callKitManager: VoIPCallKitManaging = VoIPCallKitManager.shared) {
        self.productId = productId
        self.callKitManager = callKitManager
    }

    static var available: Bool {
        #if targetEnvironment(simulator) || targetEnvironment(macCatalyst)
            return false
        #else
            return MTLCreateSystemDefaultDevice() != nil
        #endif
    }

    static var screenSharingAvailable: Bool {
        guard let group = MediaBroadcastMailbox.group,
              FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group) != nil,
              let plugins = Bundle.main.builtInPlugInsURL,
              let bundles = try? FileManager.default.contentsOfDirectory(at: plugins, includingPropertiesForKeys: nil),
              let identifier = Bundle.main.object(forInfoDictionaryKey: "MediaBroadcastExtension") as? String
        else { return false }
        return bundles.contains { Bundle(url: $0)?.bundleIdentifier == identifier }
    }

    private func ensureWindow() throws -> UIWindow {
        if let window { return window }
        guard let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene })
            .first(where: { $0.activationState == .foregroundActive || $0.activationState == .foregroundInactive })
        else {
            throw NativeMediaFailure.domain(.deviceUnavailable)
        }
        let window = ControlWindow(windowScene: scene)
        window.windowLevel = .alert + 1
        window.rootViewController = UIViewController()
        window.rootViewController?.view.backgroundColor = .clear
        window.isHidden = false
        self.window = window
        return window
    }

    func show(pending: Bool, state: MediaLocalState?) throws {
        let window = try ensureWindow()
        bar?.removeFromSuperview()
        let label = UILabel()
        label.numberOfLines = 0
        label.font = .preferredFont(forTextStyle: .caption1)
        label.textColor = .white
        label.text = callDescription(pending: pending, state: state)
        label.accessibilityLabel = label.text
        let end = UIButton(type: .system)
        end.setTitle(String(localized: .Products.mediaCallEnd), for: .normal)
        end.addAction(UIAction { [weak self] _ in self?.onEnd?() }, for: .touchUpInside)
        let revoke = UIButton(type: .system)
        revoke.setTitle(String(localized: .Products.mediaCallStopCalls), for: .normal)
        revoke.addAction(UIAction { [weak self] _ in
            guard let self else { return }
            NotificationCenter.default.post(
                name: NativeMediaBackend.permissionRevokedNotification,
                object: nil,
                userInfo: [
                    "productId": productId,
                    "permission": MediaRevokedPermission.calling
                ]
            )
        }, for: .touchUpInside)
        let controls = UIStackView(arrangedSubviews: [end, revoke])
        controls.spacing = 16
        end.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
        revoke.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
        let stack = UIStackView(arrangedSubviews: [label, controls])
        stack.axis = .vertical
        if state?.screen != .off, state != nil {
            let stop = UIButton(type: .system)
            stop.setTitle(String(localized: .Products.mediaCallStopScreen), for: .normal)
            stop.addAction(UIAction { [weak self] _ in self?.onScreenStop?() }, for: .touchUpInside)
            controls.addArrangedSubview(stop)
            stop.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
        }
        stack.spacing = 12
        stack.backgroundColor = UIColor.black.withAlphaComponent(0.95)
        stack.isLayoutMarginsRelativeArrangement = true
        stack.layoutMargins = UIEdgeInsets(top: 8, left: 12, bottom: 8, right: 12)
        stack.translatesAutoresizingMaskIntoConstraints = false
        guard let root = window.rootViewController?.view else { throw NativeMediaFailure.domain(.deviceUnavailable) }
        root.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: root.safeAreaLayoutGuide.topAnchor),
            stack.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: root.trailingAnchor)
        ])
        bar = stack
    }

    func beginSystemCall() async throws {
        guard callId == nil else { return }
        let id = UUID()
        callId = id
        do {
            try await callKitManager.startProductCall(VoIPProductCall(
                uuid: id,
                name: productId,
                didRequestEnd: { [weak self] in
                    guard let self, callId == id else { return }
                    onEnd?()
                },
                didRequestMuted: { [weak self] in
                    guard let self, callId == id else { return }
                    onMute?($0)
                },
                didChangeAudioActivation: { [weak self] in
                    guard let self, callId == id else { return }
                    onAudioActivation?($0)
                }
            ))
        } catch {
            callId = nil
            throw NativeMediaFailure.domain(.deviceUnavailable)
        }
        guard callId == id else {
            callKitManager.endProductCall(id)
            throw NativeMediaFailure.cancelled
        }
    }

    func confirmCalling(network _: Data, account _: Data) async throws -> Bool {
        try await confirm(
            title: String(localized: .Products.mediaPromptCallsTitle),
            detail: String(localized: .Products.mediaPromptCallsBody(productId: productId))
        )
    }

    func confirm(title: String, detail: String) async throws -> Bool {
        guard decision == nil, UIApplication.shared.applicationState == .active else {
            throw NativeMediaFailure.domain(.deviceUnavailable)
        }
        let window = try ensureWindow()
        return try await withCheckedThrowingContinuation { continuation in
            decision = continuation
            let alert = UIAlertController(title: title, message: detail, preferredStyle: .alert)
            let deny = String(localized: .Products.mediaPromptDeny)
            alert.addAction(UIAlertAction(title: deny, style: .destructive) { [weak self] _ in
                self?.resolve(.success(false))
            })
            let allow = String(localized: .Products.mediaPromptAllow)
            alert.addAction(UIAlertAction(title: allow, style: .default) { [weak self] _ in
                self?.resolve(.success(true))
            })
            let notNow = String(localized: .Products.mediaPromptNotNow)
            alert.addAction(UIAlertAction(title: notNow, style: .cancel) { [weak self] _ in
                self?.resolve(.failure(NativeMediaFailure.cancelled))
            })
            self.alert = alert
            window.rootViewController?.present(alert, animated: true)
        }
    }

    private func resolve(_ result: Result<Bool, Error>) {
        let continuation = decision
        decision = nil; alert = nil
        continuation?.resume(with: result)
        if bar == nil { window?.isHidden = true; window = nil }
    }

    func cancelPrompt() {
        alert?.dismiss(animated: false)
        resolve(.failure(NativeMediaFailure.cancelled))
        picker?.dismiss(animated: false); picker = nil
    }

    func showScreenPicker() throws {
        guard Self.screenSharingAvailable, UIApplication.shared.applicationState == .active,
              let identifier = Bundle.main.object(forInfoDictionaryKey: "MediaBroadcastExtension") as? String else {
            throw NativeMediaFailure.domain(.deviceUnavailable)
        }
        let root = try ensureWindow().rootViewController
        let sheet = UIViewController()
        sheet.view.backgroundColor = .systemBackground
        sheet.modalPresentationStyle = .pageSheet
        sheet.isModalInPresentation = true
        let title = UILabel()
        title.text = String(localized: .Products.mediaScreenPrompt(productId: productId))
        title.numberOfLines = 0
        // Screen sharing must not enable ReplayKit's separate mic/camera paths.
        RPScreenRecorder.shared().isMicrophoneEnabled = false
        RPScreenRecorder.shared().isCameraEnabled = false
        let picker = RPSystemBroadcastPickerView(frame: CGRect(x: 0, y: 0, width: 64, height: 64))
        picker.preferredExtension = identifier
        picker.showsMicrophoneButton = false
        NSLayoutConstraint.activate([
            picker.widthAnchor.constraint(equalToConstant: 64),
            picker.heightAnchor.constraint(equalToConstant: 64)
        ])
        let cancel = UIButton(type: .system)
        cancel.setTitle(String(localized: .Products.mediaScreenCancel), for: .normal)
        cancel.addAction(UIAction { [weak self] _ in self?.onScreenStop?() }, for: .touchUpInside)
        cancel.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
        let stack = UIStackView(arrangedSubviews: [title, picker, cancel])
        stack.axis = .vertical; stack.alignment = .center; stack.spacing = 24
        stack.translatesAutoresizingMaskIntoConstraints = false
        sheet.view.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.centerYAnchor.constraint(equalTo: sheet.view.centerYAnchor),
            stack.leadingAnchor.constraint(equalTo: sheet.view.leadingAnchor, constant: 24),
            stack.trailingAnchor.constraint(
                equalTo: sheet.view.trailingAnchor,
                constant: -24
            )
        ])
        self.picker = sheet
        root?.present(sheet, animated: true)
    }

    func dismissPicker() { picker?.dismiss(animated: true); picker = nil }

    func close() {
        cancelPrompt()
        if let callId { callKitManager.endProductCall(callId) }
        callId = nil
        bar?.removeFromSuperview(); bar = nil
        window?.isHidden = true; window = nil
    }
}

private extension NativeMediaPresentation {
    func callDescription(pending: Bool, state: MediaLocalState?) -> String {
        let status = String(localized: pending ? .Products.mediaCallStatusPreparing : .Products.mediaCallStatusActive)
        guard let state else { return "\(productId)\n\(status)" }

        let tracks = String(localized: .Products.mediaCallTracks(
            microphone: name(of: state.microphone),
            camera: name(of: state.camera),
            screen: name(of: state.screen)
        ))
        return "\(productId)\n\(status)\n\(tracks)"
    }

    func name(of track: MediaTrackState) -> String {
        switch track {
        case .off: String(localized: .Products.mediaTrackOff)
        case .starting: String(localized: .Products.mediaTrackStarting)
        case .live: String(localized: .Products.mediaTrackOn)
        case .interrupted: String(localized: .Products.mediaTrackInterrupted)
        }
    }
}
