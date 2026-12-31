import Foundation
import XCTest
@testable import CottonCandyAvatar

/// Checks the port against vectors.txt, written by the JavaScript reference.
/// Choices (family, split, tones, hues) must match exactly. Colour channels and geometry are rounded from sines,
/// cosines
/// and powers, which differ in the last bit between maths libraries, so a value that lands within 1 of the reference
/// passes; the count of those near misses is printed.
final class VectorTests: XCTestCase {
    func testVectors() throws {
        let url = try XCTUnwrap(Bundle.module.url(forResource: "vectors", withExtension: "txt"))
        let lines = try String(contentsOf: url, encoding: .utf8).split(separator: "\n").filter { !$0.hasPrefix("#") }
        var checked = 0, nearMisses = 0, failures: [String] = []
        for line in lines {
            let f = line.split(separator: " ").map(String.init)
            XCTAssertEqual(f.count, 33, line.description)
            let bytes = f[0] == "-" ? [] : stride(from: 0, to: f[0].count, by: 2).map { i -> UInt8 in
                let s = f[0].index(f[0].startIndex, offsetBy: i)
                return UInt8(f[0][s ..< f[0].index(s, offsetBy: 2)], radix: 16)!
            }
            let seed = CottonCandySpec.seed(bytes: bytes)
            var r = CottonCandySpec.Random(state: seed)
            let draws = (0 ..< 3).map { _ in String(Int(r.next() * 4_294_967_296)) }
            let spec = CottonCandySpec(seed: seed)
            let exact: [(String, String)] = [
                (String(seed), f[1]), (draws.joined(separator: " "), f[2 ... 4].joined(separator: " ")),
                (spec.family.rawValue, f[5]), (spec.split.rawValue, f[6]), (spec.cloudTone, f[7]), (
                    spec.groundTone,
                    f[8]
                ),
                (spec.lighter ? "1" : "0", f[9]), (String(spec.hues[0]), f[10]), (String(spec.hues[1]), f[11]),
            ]
            for (got, want) in exact where got != want {
                failures.append("\(f[1]): \(got) != \(want)")
            }
            let colours = [spec.one, spec.two, spec.pale1, spec.pale2, spec.edge, spec.ink, spec.inkShadow]
            for (i, c) in colours.enumerated() where c.hex != f[12 + i] {
                let want = f[12 + i].dropFirst()
                let w = stride(from: 0, to: 6, by: 2).map { Int(
                    want[want.index(want.startIndex, offsetBy: $0) ..< want.index(want.startIndex, offsetBy: $0 + 2)],
                    radix: 16
                )! }
                if zip([Int(c.red), Int(c.green), Int(c.blue)], w)
                    .allSatisfy({ abs($0 - $1) <= 1 }) { nearMisses += 1 }
                else { failures.append("\(f[1]) colour \(i): \(c.hex) != \(f[12 + i])") }
            }
            let geometry = spec.axis + spec.clouds.flatMap { [$0.x, $0.y, $0.rx, $0.ry, $0.rotation] }
            for (i, v) in geometry.enumerated() where String(v) != f[19 + i] {
                if abs(v - Int(f[19 + i])!) <= 1 { nearMisses += 1 }
                else { failures.append("\(f[1]) geometry \(i): \(v) != \(f[19 + i])") }
            }
            checked += 1
        }
        print("cotton candy vectors: \(checked) checked, \(failures.count) failures, \(nearMisses) values off by one")
        XCTAssertGreaterThanOrEqual(checked, 1_000)
        XCTAssertEqual(failures, [], failures.prefix(10).joined(separator: "\n"))
    }

    func testColorSeedReadsAccountHexAsBytes() {
        let alice = "d43593c715fdd31c61141abd04a99fd6822c8558854ccde39a5684e7a56da27d"
        XCTAssertEqual(CottonCandySpec.seed(colorSeed: alice), 1_751_689_595)
        XCTAssertEqual(CottonCandySpec.seed(colorSeed: "0x" + alice), 1_751_689_595)
        XCTAssertEqual(CottonCandySpec.seed(colorSeed: "Alice"), CottonCandySpec.seed(text: "Alice"))
    }
}
