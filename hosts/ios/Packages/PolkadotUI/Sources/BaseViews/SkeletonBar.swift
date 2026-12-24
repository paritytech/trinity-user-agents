import DesignSystem
import SwiftUI

/// A rounded bar standing in for text that is still loading.
public struct SkeletonBar: View {
    private let width: CGFloat
    private let height: CGFloat

    public init(width: CGFloat = 80, height: CGFloat = 14) {
        self.width = width
        self.height = height
    }

    public var body: some View {
        RoundedRectangle(cornerRadius: DSRadii.full)
            .fill(Color.bgSurfaceNested)
            .frame(width: width, height: height)
    }
}
