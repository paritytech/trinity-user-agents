import DesignSystem
import SwiftUI

public struct ChatReadOnlyBannerView: View {
    public init() {}

    public var body: some View {
        Text("Chat history is read-only")
            .multilineTextAlignment(.center)
            .frame(maxWidth: .infinity)
            .padding(.horizontal, DSSpacings.mediumIncreased)
            .padding(.top, DSSpacings.mediumIncreased)
            .padding(.bottom, DSSpacings.large)
            .background(Color.bgSurfaceContainer)
    }
}

public extension ChatReadOnlyBannerView {
    struct ViewModel: Equatable {
        public init() {}
    }
}

extension ChatReadOnlyBannerView.ViewModel: @preconcurrency ChatInputViewConfigurationProtocol {
    public var activateOnAppear: Bool {
        false
    }

    public var safeAreaFillColor: UIColor? {
        UIColor.bgSurfaceContainer
    }

    @MainActor
    public func makeContentView(for _: ChatInputHandling?) -> UIView {
        UIHostingConfiguration {
            ChatReadOnlyBannerView()
        }
        .margins(.all, 0)
        .makeContentView()
    }

    public func equalsTo(configuration: any ChatInputViewConfigurationProtocol) -> Bool {
        configuration is ChatReadOnlyBannerView.ViewModel
    }
}
