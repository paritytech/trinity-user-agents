import Foundation
import SwiftUI
import Testing
import UIKit
@testable import PolkadotUI

@MainActor
struct CellConfigurationReapplyTests {
    private typealias ProviderView = DiffableCollectionViewProviderView<Int, String>

    private final class BubbleRecorder {
        var updatesForCellState = 0
        var configurationsApplied = 0
    }

    private struct BubbleConfiguration: HashableContentConfiguration {
        let text: String
        let recorder: BubbleRecorder

        static func == (lhs: Self, rhs: Self) -> Bool {
            lhs.text == rhs.text
        }

        func hash(into hasher: inout Hasher) {
            hasher.combine(text)
        }

        func makeContentView() -> any UIView & UIContentView {
            BubbleContentView(configuration: self)
        }

        func updated(for _: any UIConfigurationState) -> Self {
            recorder.updatesForCellState += 1
            return self
        }
    }

    private final class BubbleContentView: UIView, UIContentView {
        private var applied: BubbleConfiguration

        var configuration: any UIContentConfiguration {
            get { applied }
            set {
                guard let configuration = newValue as? BubbleConfiguration else { return }
                configuration.recorder.configurationsApplied += 1
                applied = configuration
            }
        }

        init(configuration: BubbleConfiguration) {
            applied = configuration
            super.init(frame: .zero)
        }

        @available(*, unavailable)
        required init?(coder _: NSCoder) {
            fatalError("init(coder:) has not been implemented")
        }

        func supports(_ configuration: any UIContentConfiguration) -> Bool {
            configuration is BubbleConfiguration
        }
    }

    private struct CardView: View, Hashable {
        var body: some View {
            Text("Materials proof")
        }
    }

    private struct FixedTimestampFormatter: TimestampFormatting {
        func string(for _: Date, now _: Date) -> String {
            "6m"
        }
    }

    private struct Refresh: Equatable {
        let itemsLeftToReconfigure: [String]
        let contentViewsKept: Bool
        let bubbleUpdatesForCellState: Int
        let bubbleConfigurationsApplied: Int
    }

    private func visibleContent(showing configuration: some UIContentConfiguration) -> ProviderView.VisibleContent {
        let cell = UICollectionViewCell()
        cell.contentConfiguration = configuration
        return ProviderView.VisibleContent(cell: cell, configuration: configuration)
    }

    private func productCard() -> ProviderView.VisibleContent {
        let cell = UICollectionViewCell()
        cell.contentConfiguration = UIHostingConfiguration { CardView() }
        return ProviderView.VisibleContent(cell: cell, configuration: SwiftUIContentConfiguration(view: CardView()))
    }

    private func chatsRow() -> ProviderView.VisibleContent {
        visibleContent(showing: DSChatListItemConfiguration(
            dateFormatter: FixedTimestampFormatter(),
            avatarViewModel: .colored(text: "P", colorSeed: "polkadot"),
            sender: "Polkadot",
            message: "Materials proof",
            date: .now
        ))
    }

    private func refresh(
        _ items: [String],
        bubble: BubbleRecorder,
        visibleContent: [String: ProviderView.VisibleContent]
    ) -> Refresh {
        let contentViewsBefore = visibleContent.mapValues(\.cell.contentView)
        bubble.updatesForCellState = 0
        bubble.configurationsApplied = 0

        let itemsLeft = ProviderView.itemsLeftToReconfigure(items, afterRefreshingInPlace: visibleContent)

        return Refresh(
            itemsLeftToReconfigure: itemsLeft,
            contentViewsKept: visibleContent.allSatisfy { item, content in
                content.cell.contentView === contentViewsBefore[item]
            },
            bubbleUpdatesForCellState: bubble.updatesForCellState,
            bubbleConfigurationsApplied: bubble.configurationsApplied
        )
    }

    @Test("A visible cell whose content view supports its configuration is refreshed in place")
    func refreshUpdatesASupportingContentViewInPlace() {
        let bubble = BubbleRecorder()

        #expect(
            refresh(
                ["bubble"],
                bubble: bubble,
                visibleContent: [
                    "bubble": visibleContent(showing: BubbleConfiguration(text: "Hello", recorder: bubble))
                ]
            )
                == Refresh(
                    itemsLeftToReconfigure: [],
                    contentViewsKept: true,
                    bubbleUpdatesForCellState: 0,
                    bubbleConfigurationsApplied: 1
                )
        )
    }

    @Test("A Chats row whose hosting view cannot take its configuration, and an item off screen, are reconfigured")
    func refreshLeavesEveryOtherItemToReconfigure() {
        let bubble = BubbleRecorder()

        #expect(
            refresh(
                ["bubble", "chats-row", "off-screen"],
                bubble: bubble,
                visibleContent: [
                    "bubble": visibleContent(showing: BubbleConfiguration(text: "Hello", recorder: bubble)),
                    "chats-row": chatsRow()
                ]
            )
                == Refresh(
                    itemsLeftToReconfigure: ["chats-row", "off-screen"],
                    contentViewsKept: true,
                    bubbleUpdatesForCellState: 0,
                    bubbleConfigurationsApplied: 1
                )
        )
    }

    @Test("A visible SwiftUI card whose hosting view cannot take the card configuration keeps its content view")
    func refreshKeepsTheHostingViewOfAVisibleCard() {
        let bubble = BubbleRecorder()

        #expect(
            refresh(
                ["card"],
                bubble: bubble,
                visibleContent: ["card": productCard()]
            )
                == Refresh(
                    itemsLeftToReconfigure: [],
                    contentViewsKept: true,
                    bubbleUpdatesForCellState: 0,
                    bubbleConfigurationsApplied: 0
                )
        )
    }
}
