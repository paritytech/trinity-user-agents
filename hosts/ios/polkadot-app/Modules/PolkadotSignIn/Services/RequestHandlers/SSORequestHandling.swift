import Foundation

protocol SSORequestHandling<Message>: SendableMetatype {
    associatedtype Message
    func canHandle(_ message: Message) -> Bool

    func handle(
        message: Message,
        from host: PolkadotSignInHost
    ) async
}
