package io.paritytech.polkadotapp.feature_products_impl.presentation.funding

import io.paritytech.polkadotapp.chains.network.binding.Balance
import io.paritytech.polkadotapp.chains.network.binding.orZero
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.toBalanceOrNull
import kotlinx.collections.immutable.persistentListOf
import kotlinx.collections.immutable.toImmutableList
import uniffi.truapi.FundingAmountIssue
import uniffi.truapi.FundingDirection
import uniffi.truapi.U128
import java.math.BigDecimal
import kotlin.math.max

private val PRESETS = listOf(BigDecimal("10"), BigDecimal("50"), BigDecimal("100"))

fun FundingFlowState.toAmountUiState(): FundingAmountUiState {
    val withdraw = direction == FundingDirection.OUT
    val available = availableRails

    return FundingAmountUiState(
        isWithdraw = withdraw,
        rails = FUNDING_RAIL_ORDER.map { FundingRailTab(it, selected = it == rail, enabled = it in available) }.toImmutableList(),
        amount = format.figure(amount),
        hasAmount = amount.signum() > 0,
        available = spendable?.takeIf { withdraw }?.let { format.label(cashAmount(it)) },
        note = amountNote(),
        presets = if (withdraw) persistentListOf() else PRESETS.map { FundingPreset(it, format.figure(it)) }.toImmutableList(),
        canContinue = canContinue,
    )
}

private fun FundingFlowState.amountNote(): FundingAmountNote? = when (val issue = amountIssue) {
    is FundingAmountIssue.BelowMinimum -> FundingAmountNote.BelowMinimum(cashLabel(issue.min))
    is FundingAmountIssue.AboveMaximum -> FundingAmountNote.AboveMaximum(cashLabel(issue.max))
    FundingAmountIssue.NotEnoughBalance -> FundingAmountNote.NotEnough(format.symbol())
    null -> amountLimits.minimum?.let {
        FundingAmountNote.Minimum(format.label(it), withdraw = direction == FundingDirection.OUT)
    }
}

private const val SECONDS_PER_MINUTE = 60.0
private const val MINUTES_PER_HOUR = 60
private const val HOURS_PER_DAY = 24
private const val RATE_SCALE = 4

private fun FundingFlowState.cashLabel(units: U128): String = format.label(cashAmount(units.balance()))

private fun U128.balance(): Balance = toBalanceOrNull().orZero()
