import DesignSystem
import PolkadotUI
import SwiftUI
import TrUAPIHost

/// An ended session's detail screen: what moved, how, through whom, the ids
/// to quote to support, and when. A failure also shows the step it stopped
/// on and why, with a way to start a new session.
struct FundingEndedView: View {
    let ended: FundingEndedSession
    let viewModel: FundingEndedViewModel
    let branding: FundingProviderBranding
    var onFees: (() -> Void)?
    let onCopy: () -> Void
    let onClose: () -> Void
    let onStartOver: () -> Void

    @State private var providerName: String?

    var body: some View {
        VStack(spacing: DSSpacings.mediumIncreased) {
            ScrollView {
                VStack(spacing: DSSpacings.medium) {
                    headline
                    if !ended.succeeded || ended.waitingAt != nil {
                        stepCard
                    }
                    rows
                }
            }

            bottomAction
        }
        .task(id: ended.providerId) { await loadProviderName() }
    }
}

// MARK: - Sections

private extension FundingEndedView {
    var headline: some View {
        VStack(spacing: DSSpacings.small) {
            statusIcon
            if let figure = viewModel.figure {
                DSAmount(
                    amount: figure,
                    symbol: viewModel.symbol,
                    typography: .amountFigure(digits: figure.filter(\.isNumber).count)
                )
                .foregroundStyle(amountColor)
                .lineLimit(1)
                .minimumScaleFactor(0.5)
            }
            if ended.succeeded {
                Text(verbatim: viewModel.endedAt)
                    .typography(.bodySmall)
                    .foregroundStyle(.fgSecondary)
            }
        }
        .padding(.top, DSSpacings.small)
    }

    var statusIcon: some View {
        let name =
            if !ended.succeeded {
                "xmark"
            } else {
                ended.direction == .in ? "plus" : "arrow.up.right"
            }
        return Image(systemName: name)
            .font(.system(size: 16, weight: .semibold))
            .foregroundStyle(ended.succeeded ? Color.fgPrimary : Color.fgError)
            .frame(width: 40, height: 40)
            .background(ended.succeeded ? Color.bgSurfaceMain : Color.bgStatusError.opacity(0.25), in: Circle())
    }

    var amountColor: Color {
        guard ended.succeeded else { return .fgTertiary }
        return ended.direction == .in ? .fgSuccess : .fgPrimary
    }

    var stepCard: some View {
        VStack(spacing: DSSpacings.zero) {
            FundingStepBar(steps: steps)
                .padding(.horizontal, DSSpacings.mediumIncreased)
                .padding(.vertical, DSSpacings.medium)
                .background(.bgSurfaceMain, in: RoundedRectangle(cornerRadius: DSRadii.large))

            if !note.isEmpty {
                Text(verbatim: note)
                    .typography(.bodySmall)
                    .foregroundStyle(.fgSecondary)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: .infinity)
                    .padding(.horizontal, DSSpacings.medium)
                    .padding(.vertical, DSSpacings.smallIncreased)
            }
        }
        .background(.bgSurfaceNested, in: RoundedRectangle(cornerRadius: DSRadii.large))
    }

    /// What is known about the session, one row each; a value the summary
    /// does not hold has no row.
    var rows: some View {
        VStack(spacing: DSSpacings.extraSmall) {
            if let paid = viewModel.quoted {
                ValueRow(title: amountCaption, action: ended.quote == nil ? nil : onFees) {
                    value(paid)
                }
            }

            if let settled = viewModel.settled {
                ValueRow(title: settledCaption) {
                    VStack(alignment: .trailing, spacing: DSSpacings.extraSmall) {
                        value(settled)
                        if let requested = viewModel.requested {
                            Text(verbatim: String(localized: .Funding.endedRequested(amount: requested)))
                                .typography(.bodySmall)
                                .foregroundStyle(.fgSecondary)
                                .multilineTextAlignment(.trailing)
                        }
                    }
                }
            }

            if let method {
                ValueRow(title: String(localized: .Funding.endedMethod)) {
                    value(method)
                }
            }

            if let providerName {
                ValueRow(title: String(localized: .Funding.summaryProvider)) {
                    value(providerName)
                }
            }

            if let payout = payoutText {
                ValueRow(title: String(localized: .Funding.endedPayout)) {
                    value(payout)
                }
            }

            if ended.payoutState == .pending, let eta = viewModel.eta {
                ValueRow(title: String(localized: .Funding.summaryArrives)) {
                    value(eta)
                }
            }

            if let transactionId = nonEmpty(ended.summary.transactionId) {
                CopyValueRow(
                    title: String(localized: .Funding.endedTransactionId),
                    text: transactionId,
                    truncatesMiddle: true,
                    onCopy: onCopy
                )
            }

            if let reference = nonEmpty(ended.summary.reference) {
                CopyValueRow(
                    title: String(localized: .Funding.depositReference),
                    text: reference,
                    onCopy: onCopy
                )
            }

            ValueRow(title: String(localized: .Funding.progressStepStarted)) {
                value(dateTime(ended.openedAt))
            }

            ValueRow(title: endedCaption) {
                value(dateTime(ended.endedAt))
            }
        }
    }

    var bottomAction: some View {
        Group {
            if ended.succeeded {
                DSButton(.Common.close, style: .secondary, expands: true, action: onClose)
            } else {
                DSButton(.Funding.endedStartOver, expands: true, action: onStartOver)
            }
        }
    }
}

// MARK: - Text

private extension FundingEndedView {
    var steps: [FundingStepBar.Step] {
        if let waitingAt = ended.waitingAt {
            return ended.steps.enumerated().map { index, step in
                let state: FundingStepBar.State =
                    index < waitingAt ? .done : index == waitingAt ? .current(isAmber: false) : .upcoming
                return FundingStepBar.Step(title: title(step), state: state)
            }
        }
        let stoppedAt = ended.stoppedAt ?? ended.steps.count
        return ended.steps.enumerated().map { index, step in
            if index < stoppedAt {
                FundingStepBar.Step(title: title(step), state: .done)
            } else if index == stoppedAt {
                FundingStepBar.Step(title: stoppedTitle(step), state: .failed)
            } else {
                FundingStepBar.Step(title: title(step), state: .upcoming)
            }
        }
    }

    func title(_ step: FundingStep) -> String {
        FundingStepBar.title(step, direction: ended.direction)
    }

    /// The failed step, named for what went wrong on it.
    func stoppedTitle(_ step: FundingStep) -> String {
        switch ended.outcome {
        case .open,
             .succeeded:
            return title(step)
        case .payoutFailed:
            return String(localized: .Funding.activityPayoutFailed)
        case .failed(.refunded):
            return String(localized: .Funding.failureRefunded)
        case .failed:
            guard step == .received else { return title(step) }
            if ended.direction == .out { return String(localized: .Funding.endedStepSendingFailed) }
            if ended.isDeclined { return String(localized: .Funding.failureDeclined) }
            return String(localized: .transactionFailureTitle)
        }
    }

    /// Why it did not go through, under the steps.
    var note: String {
        switch ended.outcome {
        case .open,
             .succeeded:
            return ""
        case let .payoutFailed(reason):
            if let refunded = viewModel.refunded {
                return String(localized: .Funding.endedWithdrawRefunded(amount: refunded))
            }
            switch ended.rail {
            case .crypto: return String(localized: .Funding.progressPayoutFailed(reason: reason))
            case .card: return String(localized: .Funding.endedPayoutFailedCard)
            case .bank,
                 nil: return String(localized: .Funding.endedPayoutFailed)
            }
        case .failed(.cancelled):
            if let refunded = viewModel.refunded {
                return String(localized: .Funding.activityRefundedAmount(amount: refunded))
            }
            return ended.direction == .in ? topUpNote(.cancelled) : withdrawNote(.cancelled)
        case let .failed(failure):
            return ended.direction == .in ? topUpNote(failure) : withdrawNote(failure)
        }
    }

    func topUpNote(_ failure: FundingFailure) -> String {
        if ended.isDeclined {
            switch ended.rail {
            case .bank: return String(localized: .Funding.endedBankDeclined)
            case .card: return String(localized: .Funding.endedCardDeclined)
            case .crypto,
                 nil: return String(localized: .Funding.endedTopUpFailed)
            }
        }

        switch failure {
        case .refunded:
            return refundedNote
        case .cancelled,
             .expired,
             .other:
            return String(localized: .Funding.endedTopUpFailed)
        default:
            return failure.reasonText
        }
    }

    var refundedNote: String {
        let paid = viewModel.quoted
        switch ended.rail {
        case .bank:
            return paid.map { String(localized: .Funding.endedRefundedBank(amount: $0)) }
                ?? String(localized: .Funding.endedRefundedBankUnknown)
        case .crypto:
            return String(localized: .Funding.endedRefundedCrypto)
        case .card,
             nil:
            return paid.map { String(localized: .Funding.endedRefundedCard(amount: $0)) }
                ?? String(localized: .Funding.endedRefundedCardUnknown)
        }
    }

    func withdrawNote(_ failure: FundingFailure) -> String {
        let amount = viewModel.amount
        switch failure {
        case .refunded:
            return String(localized: .Funding.endedWithdrawRefunded(amount: amount))
        case .cancelled,
             .expired,
             .other:
            return String(localized: .Funding.endedWithdrawFailed(amount: amount))
        default:
            return failure.reasonText
        }
    }

    var amountCaption: String {
        switch (ended.direction, ended.rail) {
        case (.in, .card):
            String(localized: .Funding.endedPaid)
        case (.in, _):
            String(localized: .Funding.endedSent)
        case (.out, _) where ended.succeeded:
            String(localized: .Funding.endedReceived)
        case (.out, _):
            String(localized: .Funding.endedWithdrawalAmount)
        }
    }

    var settledCaption: String {
        ended.direction == .in ? String(localized: .Funding.endedCredited) : String(localized: .Funding.endedDebited)
    }

    var endedCaption: String {
        ended.succeeded ? String(localized: .Common.completed) : String(localized: .Funding.endedEnded)
    }

    /// How the user paid or was paid, with the network for crypto.
    var method: String? {
        guard let rail = ended.rail else { return nil }
        switch rail {
        case .card:
            return String(localized: .Funding.railCard)
        case .bank:
            return String(localized: .Funding.endedMethodBank)
        case .crypto:
            let crypto = String(localized: .Funding.railCrypto)
            guard let network = nonEmpty(ended.network) else { return crypto }
            let name = FundingNetwork(id: network).name
            return String(localized: .Funding.endedMethodNetwork(method: crypto, network: name))
        }
    }

    var payoutText: String? {
        switch ended.payoutState {
        case .pending: String(localized: .Funding.endedPayoutPending)
        case .paidOut: String(localized: .Funding.endedPayoutPaidOut)
        case .failed: String(localized: .Funding.endedPayoutFailedStatus)
        case nil: nil
        }
    }

    func dateTime(_ date: Date) -> String {
        date.formatted(date: .abbreviated, time: .shortened)
    }

    func nonEmpty(_ text: String?) -> String? {
        guard let text, !text.isEmpty else { return nil }
        return text
    }

    func value(_ text: String) -> some View {
        Text(verbatim: text)
            .typography(.bodyLargeEmphasized)
            .foregroundStyle(.fgPrimary)
            .multilineTextAlignment(.trailing)
    }

    func loadProviderName() async {
        guard let providerId = ended.providerId else { return }
        providerName = await branding.brand(for: providerId).name
    }
}

/// An ended session on a sheet of its own, drawn from its history record.
struct FundingEndedSheetView: View {
    let ended: FundingEndedSession
    let viewModel: FundingEndedViewModel
    let branding: FundingProviderBranding
    var onClose: () -> Void = {}
    var onStartOver: () -> Void = {}
    var onCopy: () -> Void = {}
    /// Runs once, when the sheet first appears.
    var onShown: () -> Void = {}

    @State private var hasAppeared = false

    var body: some View {
        FundingEndedView(
            ended: ended,
            viewModel: viewModel,
            branding: branding,
            onCopy: onCopy,
            onClose: onClose,
            onStartOver: onStartOver
        )
        .fundingScreen()
        .onAppear {
            guard !hasAppeared else { return }
            hasAppeared = true
            onShown()
        }
    }
}
