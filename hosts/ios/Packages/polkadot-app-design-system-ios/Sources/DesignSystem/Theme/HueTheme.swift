import Foundation
import UIKit

/// A theme built from one hue by the color generator's rules, read from the table it writes
/// (Tools/generate-hue-themes.mjs): 360 day rows, 360 night rows, then the designed hue themes by day.
final class HueTheme: CommonTheme, @unchecked Sendable {
    convenience init(key: HueThemeKey) {
        self.init(
            id: key.rawValue,
            night: key.night,
            rowIndex: (key.night ? 360 : 0) + key.degrees
        )
    }

    /// A designed hue theme (Tokyo, Lisbon, Malta), generated from its own seed.
    convenience init?(designed id: String) {
        guard let offset = DesignedHueThemeRows.ids.firstIndex(of: id) else { return nil }
        self.init(id: id, night: false, rowIndex: 720 + offset)
    }

    private init(id: String, night: Bool, rowIndex: Int) {
        super.init(
            id: id,
            statusBarStyle: night ? .lightContent : .darkContent,
            colors: HueThemeColors(HueThemeTable.shared.row(rowIndex))
        )
    }
}

private struct HueThemeTable {
    static let shared = HueThemeTable()

    private let values: [UInt32]
    private let tokenCount = ThemeColor.allCases.count

    private init() {
        guard
            let url = Bundle.module.url(forResource: "hue-themes", withExtension: "bin"),
            let data = try? Data(contentsOf: url)
        else {
            preconditionFailure("hue-themes.bin is missing from the DesignSystem bundle")
        }
        values = data.withUnsafeBytes { buffer in
            buffer.bindMemory(to: UInt32.self).map { UInt32(littleEndian: $0) }
        }
        let rowCount = 720 + DesignedHueThemeRows.ids.count
        precondition(values.count == rowCount * tokenCount, "hue-themes.bin does not match ThemeColorsProtocol")
    }

    func row(_ index: Int) -> ArraySlice<UInt32> {
        values[index * tokenCount ..< (index + 1) * tokenCount]
    }
}
