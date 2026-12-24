import Foundation
import Testing
@testable import FoundationExt

struct URLLogDescriptionTests {
    @Test(arguments: [
        ("https://user:pw@dim2.paseo.li/play?open=new#x", "https://dim2.paseo.li/play"),
        ("http://localhost:3000/play", "http://localhost:3000/play"),
        ("polkadot://worker.dim2.paseo/index.js", "polkadot://worker.dim2.paseo/index.js")
    ])
    func keepsOnlyWhatNamesThePage(url: String, expected: String) throws {
        #expect(try #require(URL(string: url)).logDescription == expected)
    }
}
