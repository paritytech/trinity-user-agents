import Foundation

struct UsernameMetadata {
    let minLength: Int
    let maxLength: Int

    static let `default` = UsernameMetadata(minLength: 6, maxLength: 30)
}

struct UsernameResponse: Decodable {
    enum CodingKeys: String, CodingKey {
        case baseUsername = "base_username"
        case digits
        case username
    }

    let baseUsername: String
    let digits: String
    let username: String
}
