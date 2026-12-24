package io.paritytech.polkadotapp.feature_balances_api.data.type

import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.Chain

interface TokenBalanceTypeRegistry {
    fun typeFor(chainAsset: Chain.Asset): TokenBalanceType
}
