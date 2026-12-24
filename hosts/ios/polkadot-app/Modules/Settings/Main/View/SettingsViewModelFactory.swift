import ExternalAccessibility
import Foundation
import SwiftUI
import PolkadotUI
import Coinage

struct SettingsContentInput {
    let visibleCells: Set<SettingsViewModel.CellType>
    let attentionItems: Set<SettingsViewModel.CellType>
    let isRestoredBalanceWaiting: Bool
    let selectedCurrencyCode: String?
    let selectedThemeName: String?
    let selectedPrivacyStrategy: RecyclingStrategyType?
    let paymentsBackupStatus: CoinageAccountBackupStatus?
    let appVersion: String?
    let isTabBarLabelsEnabled: Bool
    let isTabBarAlwaysShown: Bool
    let onSelect: (SettingsViewModel.CellType) -> Void
    let onSelectPrivacyStrategy: (RecyclingStrategyType) -> Void
    let onShowPrivacyInfo: () -> Void
    let onToggleTabBarLabels: (Bool) -> Void
    let onToggleTabBarAlwaysShown: (Bool) -> Void
}

protocol SettingsViewModelMaking {
    func makeContent(_ input: SettingsContentInput) -> SettingsViewModel.Content
}

final class SettingsViewModelFactory: SettingsViewModelMaking {
    func makeContent(_ input: SettingsContentInput) -> SettingsViewModel.Content {
        let sections: [SettingsViewLayout.Section] = SettingsViewModel.Section.allCases
            .compactMap { section -> SettingsViewLayout.Section? in
                let cells = section.cells.filter(input.visibleCells.contains)
                guard !cells.isEmpty else { return nil }
                return SettingsViewLayout.Section(
                    id: section.rawValue,
                    header: section.header,
                    leadingContent: privacyLeadingContent(for: section, input: input),
                    items: cells.map { cellType in
                        makeItem(cellType: cellType, input: input)
                    }
                )
            }
        return SettingsViewModel.Content(sections: sections, appVersion: input.appVersion)
    }
}

private extension SettingsViewModelFactory {
    func privacyLeadingContent(
        for section: SettingsViewModel.Section,
        input: SettingsContentInput
    ) -> AnyView? {
        guard section == .security, let selectedStrategy = input.selectedPrivacyStrategy else { return nil }
        return AnyView(
            PaymentPrivacyModeCard(
                selected: selectedStrategy,
                onSelect: input.onSelectPrivacyStrategy,
                onShowInfo: input.onShowPrivacyInfo
            )
        )
    }

    func makeItem(
        cellType: SettingsViewModel.CellType,
        input: SettingsContentInput
    ) -> DSMenuListItem {
        let attention = attention(for: cellType, input: input)
        let isStatic = cellType == .tabBarLabels || cellType == .tabBarAlwaysShown || cellType == .paymentsBackup
        return DSMenuListItem(
            id: cellType,
            title: cellType.title,
            description: attention?.message,
            style: attention?.style ?? .default,
            icon: icon(for: cellType),
            rightSlot: rightSlot(for: cellType, input: input),
            accessibilityId: AccessibilityID.Settings.menuItem(for: cellType),
            action: isStatic ? nil : { input.onSelect(cellType) }
        )
    }

    func attention(
        for cellType: SettingsViewModel.CellType,
        input: SettingsContentInput
    ) -> (message: String, style: DSMenuListItemStyle)? {
        if cellType == .backup, input.isRestoredBalanceWaiting {
            return (String(localized: .BalanceSync.settingsRowDescription), .attentionDot)
        }
        guard input.attentionItems.contains(cellType), let details = cellType.attentionDetails else {
            return nil
        }
        return (details.message, .attention)
    }

    func statusText(for status: CoinageAccountBackupStatus) -> String {
        switch status {
        case .registering: String(localized: .settingsPaymentsBackupStatusRegistering)
        case .delayed: String(localized: .settingsPaymentsBackupStatusDelayed)
        case .completed: String(localized: .settingsPaymentsBackupStatusCompleted)
        }
    }

    func icon(for cellType: SettingsViewModel.CellType) -> ImageResource? {
        switch cellType {
        case .backup: .iconCloud
        case .paymentsBackup: .iconDollar
        case .theme: .iconPalette
        case .tabBarLabels: .iconTabBarItems
        case .tabBarAlwaysShown: .iconHideDocklet
        case .currency: .iconDollar
        case .linkedDevices: .iconLaptopMinimal
        case .apps: .iconGrid
        case .blockedUsers: .iconBlock
        case .legalSupport: .iconFile
        }
    }

    func rightSlot(
        for cellType: SettingsViewModel.CellType,
        input: SettingsContentInput
    ) -> DSMenuListItemRightSlot.Style? {
        switch cellType {
        case .theme:
            input.selectedThemeName.map(DSMenuListItemRightSlot.Style.labelChevron)
        case .paymentsBackup:
            input.paymentsBackupStatus.map { .labelOnly(statusText(for: $0)) }
        case .tabBarLabels:
            .toggle(Binding(
                get: { input.isTabBarLabelsEnabled },
                set: input.onToggleTabBarLabels
            ))
        case .tabBarAlwaysShown:
            .toggle(Binding(
                get: { !input.isTabBarAlwaysShown },
                set: { input.onToggleTabBarAlwaysShown(!$0) }
            ))
        case .currency:
            if let selectedCurrencyCode = input.selectedCurrencyCode {
                .labelChevron(selectedCurrencyCode)
            } else {
                .chevron
            }
        case .backup,
             .linkedDevices,
             .apps,
             .blockedUsers,
             .legalSupport:
            .chevron
        }
    }
}
