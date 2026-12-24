import SwiftUI

/// The chain rings side by side, one per chain, at their own size.
public struct ChainStatusRingsView: View {
    public let models: [ChainConnectionStatusViewModel]

    public init(models: [ChainConnectionStatusViewModel]) {
        self.models = models
    }

    public var body: some View {
        HStack(spacing: ChainConnectionStatusBarView.ringSpacing) {
            ForEach(models) { viewModel in
                ChainStatusRingView(
                    viewModel: viewModel,
                    palette: .monochrome,
                    diameter: ChainConnectionStatusBarView.ringDiameter
                )
            }
        }
    }
}
