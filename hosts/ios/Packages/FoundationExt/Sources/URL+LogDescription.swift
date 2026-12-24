import Foundation

public extension URL {
    /// The URL without its credentials, query and fragment, which can hold user data.
    var logDescription: String {
        var components = URLComponents(url: self, resolvingAgainstBaseURL: false)
        components?.user = nil
        components?.password = nil
        components?.query = nil
        components?.fragment = nil

        return components?.string ?? "unreadable URL"
    }
}
