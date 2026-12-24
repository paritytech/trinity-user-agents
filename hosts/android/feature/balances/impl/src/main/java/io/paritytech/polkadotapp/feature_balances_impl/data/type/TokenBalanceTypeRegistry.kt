package io.paritytech.polkadotapp.feature_balances_impl.data.type

import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.Chain
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.Chain.Asset.Type
import io.paritytech.polkadotapp.feature_balances_api.data.type.TokenBalanceType
import io.paritytech.polkadotapp.feature_balances_api.data.type.TokenBalanceTypeRegistry
import io.paritytech.polkadotapp.feature_balances_impl.data.type.assets.AssetsTokenBalanceType
import io.paritytech.polkadotapp.feature_balances_impl.data.type.nativeType.NativeTokenBalanceType
import io.paritytech.polkadotapp.feature_balances_impl.data.type.orml.OrmlTokenBalanceType
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
internal class RealTokenBalanceTypeRegistry @Inject constructor(
    private val nativeFactory: NativeTokenBalanceType.Factory,
    private val assetsFactory: AssetsTokenBalanceType.Factory,
    private val ormlFactory: OrmlTokenBalanceType.Factory,
    private val unsupportedBalanceSource: UnsupportedTokenBalanceType,
) : TokenBalanceTypeRegistry {
    override fun typeFor(chainAsset: Chain.Asset): TokenBalanceType {
        return when (chainAsset.type) {
            Type.Native -> nativeFactory.create(chainAsset)
            is Type.Assets -> assetsFactory.create(chainAsset)
            is Type.Orml -> ormlFactory.create(chainAsset)
            Type.Unsupported -> unsupportedBalanceSource
        }
    }
}
