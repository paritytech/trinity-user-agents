package io.paritytech.polkadotapp.feature_balances_impl.data.type.orml.model

import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.Chain
import io.paritytech.polkadotapp.chains.network.binding.Balance
import io.paritytech.polkadotapp.feature_balances_api.domain.model.TokenBalance
import io.paritytech.polkadotapp.feature_balances_impl.domain.model.legacy
import kotlinx.serialization.Serializable

@Serializable
internal data class OrmlAssetAccount(
    val free: Balance,
    val reserved: Balance,
    val frozen: Balance
) {
    companion object {
        fun empty() = OrmlAssetAccount(
            free = Balance.ZERO,
            reserved = Balance.ZERO,
            frozen = Balance.ZERO
        )
    }
}

internal fun OrmlAssetAccount.toTokenBalance(
    chainAsset: Chain.Asset,
): TokenBalance {
    return TokenBalance.legacy(
        token = chainAsset,
        free = free,
        frozen = frozen,
        reserved = reserved,
    )
}

internal fun OrmlAssetAccount?.orEmpty(): OrmlAssetAccount {
    return this ?: OrmlAssetAccount.empty()
}
