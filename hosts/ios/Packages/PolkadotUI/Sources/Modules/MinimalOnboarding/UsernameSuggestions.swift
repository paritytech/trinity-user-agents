import Foundation

/// Makes the names and numbers the Minimal screen offers.
public protocol UsernameGenerating {
    func name() -> String
    func digits() -> Int
    /// One of the free numbers for a name, when the one shown is taken.
    func digits(from free: [Int]) -> Int?
}

public struct RandomUsernameGenerator: UsernameGenerating {
    public init() {}

    public func name() -> String {
        UsernameSuggestions.name()
    }

    public func digits() -> Int {
        Int.random(in: 1 ... 99)
    }

    public func digits(from free: [Int]) -> Int? {
        free.randomElement()
    }
}

enum UsernameSuggestions {
    private static let adjectives = [
        "quiet", "lunar", "velvet", "cosmic", "amber", "brisk", "silver", "nimble", "solar", "misty", "bold", "clever",
        "gentle", "hidden", "polar", "rapid", "sunny", "witty", "coral", "crimson", "dusky", "golden", "hazy", "ivory",
        "jolly", "mellow", "neon", "olive", "plush", "rustic", "stellar", "tidal", "urban", "vivid", "wild", "zesty",
        "frosty", "noble", "swift", "calm"
    ]

    private static let nouns = [
        "otter", "falcon", "fern", "comet", "maple", "lynx", "harbor", "pixel", "koala", "orbit", "cedar", "heron",
        "meadow", "nova", "panda", "quartz", "raven", "sparrow", "tiger", "willow", "yak", "badger", "canyon", "dune",
        "ember", "fjord", "gecko", "iris", "jaguar", "kiwi", "lotus", "marlin", "nebula", "owl", "pebble", "reef",
        "summit", "tulip", "walrus", "zephyr", "parrot", "bison"
    ]

    static let minLength = 7
    static let maxLength = 20
    static let oneLineLength = 10

    /// Where a name longer than one line takes goes onto its second: after one of our adjectives when it starts with
    /// one, else halfway.
    static func lineBreak(in name: String) -> Int? {
        guard name.count > oneLineLength else { return nil }
        let adjective = adjectives
            .filter { name.hasPrefix($0) && name.count - $0.count >= 3 }
            .map(\.count)
            .max() ?? 0
        if adjective > 0, max(adjective, name.count - adjective) <= 13 {
            return adjective
        }
        return (name.count + 1) / 2
    }

    static func name() -> String {
        while true {
            let name = (adjectives.randomElement() ?? "quiet") + (nouns.randomElement() ?? "otter")
            if (minLength ... 16).contains(name.count) {
                return name
            }
        }
    }
}
