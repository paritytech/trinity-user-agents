import CoreGraphics
import Testing
@testable import PolkadotUI

/// With the keyboard up on a short screen the name and its number must stay above the keys while the question keeps
/// its place, so the name gives up size, as little as it can.
@MainActor
struct NameFitTests {
    @Test func roomForTheFullNameKeepsItsSize() {
        let full = UsernameTextView.fullSize

        #expect(NameFit.size(fitting: NameFit.height(size: full)) == full)
    }

    @Test func aShortScreenGetsTheLargestNameThatFits() {
        let room = NameFit.height(size: 44) + 3
        let size = NameFit.size(fitting: room)

        #expect(NameFit.height(size: size) <= room)
        #expect(NameFit.height(size: size + 0.5) > room)
    }

    @Test func theNameNeverGetsSmallerThanTheWidthAllows() {
        #expect(NameFit.size(fitting: 40) == UsernameTextView.minimumSize)
    }
}
