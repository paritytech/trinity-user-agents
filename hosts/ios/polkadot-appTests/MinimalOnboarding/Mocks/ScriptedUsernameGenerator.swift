import PolkadotUI

/// Gives the scripted names and numbers first, then made-up names of letters that never repeat.
final class ScriptedUsernameGenerator: UsernameGenerating {
    private var names: [String]
    private var numbers: [Int]
    private var spares = 0

    init(names: [String], digits: [Int] = [7]) {
        self.names = names
        numbers = digits
    }

    func name() -> String {
        guard names.isEmpty else { return names.removeFirst() }
        spares += 1
        return "spare" + Self.letters(spares)
    }

    func digits() -> Int {
        numbers.count > 1 ? numbers.removeFirst() : numbers.first ?? 7
    }

    func digits(from free: [Int]) -> Int? {
        free.first
    }

    private static func letters(_ number: Int) -> String {
        var number = number
        var letters = ""
        repeat {
            letters.append(Character(UnicodeScalar(UInt8(97 + number % 26))))
            number /= 26
        } while number > 0
        return letters
    }
}
