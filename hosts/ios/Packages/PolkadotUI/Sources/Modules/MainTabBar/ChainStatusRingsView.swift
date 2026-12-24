import SwiftUI

public struct ChainStatusRingsView: View {
    private static let ringDiameter: CGFloat = 20
    private static let ringSpacing: CGFloat = 6

    private let models: [ChainConnectionStatusViewModel]

    public init(models: [ChainConnectionStatusViewModel]) {
        self.models = models
    }

    public var body: some View {
        HStack(spacing: Self.ringSpacing) {
            ForEach(models) { viewModel in
                ChainStatusRingView(
                    viewModel: viewModel,
                    palette: .monochrome,
                    diameter: Self.ringDiameter
                )
            }
        }
    }
}
