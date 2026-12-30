import Foundation

protocol PolkadotSignInServiceOutputProtocol: AnyObject {
    func didReceiveSignInUrl(_ url: URL)
}

final class PolkadotSignInService {
    let host = "pair"

    weak var output: PolkadotSignInServiceOutputProtocol?
}

extension PolkadotSignInService: URLHandlingServiceProtocol {
    func handle(url: URL) -> Bool {
        guard url.host() == host, AppDeeplinkMatcher().isAppDeeplink(url) else {
            return false
        }

        output?.didReceiveSignInUrl(url)
        return true
    }
}
