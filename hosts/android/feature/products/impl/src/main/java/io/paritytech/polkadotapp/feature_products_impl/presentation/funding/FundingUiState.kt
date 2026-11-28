package io.paritytech.polkadotapp.feature_products_impl.presentation.funding

import kotlinx.collections.immutable.ImmutableList
import uniffi.truapi.FundingRail
import java.math.BigDecimal

enum class FundingScreen {
    AMOUNT,
}

data class FundingAmountUiState(
    val isWithdraw: Boolean,
    val rails: ImmutableList<FundingRailTab>,
    val amount: String,
    val hasAmount: Boolean,
    val available: String?,
    val note: FundingAmountNote?,
    val presets: ImmutableList<FundingPreset>,
    val canContinue: Boolean,
)

data class FundingRailTab(
    val rail: FundingRail,
    val selected: Boolean,
    val enabled: Boolean,
)

data class FundingPreset(
    val value: BigDecimal,
    val label: String,
)

sealed interface FundingAmountNote {
    val isError: Boolean

    data class Minimum(val amount: String, val withdraw: Boolean) : FundingAmountNote {
        override val isError = false
    }

    data class BelowMinimum(val amount: String) : FundingAmountNote {
        override val isError = true
    }

    data class AboveMaximum(val amount: String) : FundingAmountNote {
        override val isError = true
    }

    data class NotEnough(val symbol: String) : FundingAmountNote {
        override val isError = true
    }
}
