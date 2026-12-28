import Foundation
import TrUAPIHost

@MainActor
protocol StackNoticeWireframeProtocol: AnyObject {
    func show(_ message: LocalizedStringResource, onClose: @escaping () -> Void)
    func hide()
}

protocol StackNoticeInteractorInputProtocol: AnyObject {
    func setup()
    func throttle()
}

@MainActor
protocol StackNoticeInteractorOutputProtocol: AnyObject {
    func didReceive(status: StackStatus)
    func didBecomeActive()
}

/// Called on a core thread, once for each status in the order the core reports them.
protocol StackStatusReceiving: AnyObject {
    func receive(status: StackStatus)
}
