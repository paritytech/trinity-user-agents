import Testing
@testable import PolkadotUI

struct AmountKeypadTests {
    @Test func theKeypadEditsAnAmountOfAtMostTwoDecimals() {
        let apply = { (key: AmountKeypad.Key, text: String) in AmountKeypad.apply(key, to: text) }

        #expect(apply(.digit("5"), "") == "5")
        #expect(apply(.digit("5"), "0") == "5")
        #expect(apply(.point, "") == "0.")
        #expect(apply(.point, "12.") == "12.")
        #expect(apply(.digit("9"), "12.3") == "12.39")
        #expect(apply(.digit("9"), "12.39") == "12.39")
        #expect(apply(.digit("1"), "1234567") == "1234567")
        #expect(apply(.delete, "12.3") == "12.")
        #expect(apply(.delete, "") == "")
    }

    @Test func theLimitsAreTheCallers() {
        #expect(AmountKeypad.apply(.digit("1"), to: "12", maximumIntegerDigits: 2) == "12")
        #expect(AmountKeypad.apply(.digit("1"), to: "1.234", maximumFractionDigits: 4) == "1.2341")
        #expect(AmountKeypad.apply(.point, to: "12", maximumFractionDigits: 0) == "12")
    }
}
