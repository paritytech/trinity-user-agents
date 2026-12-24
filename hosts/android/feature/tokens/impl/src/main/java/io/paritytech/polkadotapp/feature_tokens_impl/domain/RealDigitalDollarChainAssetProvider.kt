package io.paritytech.polkadotapp.feature_tokens_impl.domain

import io.paritytech.polkadotapp.chains.multiNetwork.ChainRegistry
import io.paritytech.polkadotapp.chains.multiNetwork.ChainWithAsset
import io.paritytech.polkadotapp.chains.multiNetwork.KnownChains
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.Chain
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.ChainAssetId
import io.paritytech.polkadotapp.common.data.network.TestnetEnvironment
import io.paritytech.polkadotapp.common.data.stack.StackServicesProvider
import io.paritytech.polkadotapp.feature_tokens_api.domain.ChainAssetProvider
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import timber.log.Timber
import javax.inject.Inject

class RealDigitalDollarChainAssetProvider @Inject constructor(
    private val knownChains: KnownChains,
    private val chainRegistry: ChainRegistry,
    private val testnetEnvironment: TestnetEnvironment,
    private val stackServices: StackServicesProvider,
) : ChainAssetProvider {
    companion object {
        private const val PUSD_PEOPLE_NIGHTLY = 1
        private const val PUSD_PEOPLE_PRODUCTION = 1
        private const val HOLLAR_PEOPLE_UNSTABLE = 65
    }

    override fun chainId() = knownChains.people

    override suspend fun chain() = chainRegistry.getChain(chainId())

    // The chain has the asset once Remote Config lists it or the core has read it from the chain, which can be after a
    // feature first asks for it. The core reads only an asset the stack names, so no other is waited for.
    override suspend fun asset(): Chain.Asset {
        val listed = chainRegistry.chainsById.map { chains -> chains[chainId()]?.assetsById?.get(assetId()) }
        listed.first()?.let { return it }

        val services = stackServices.services()
            .getOrElse { throw IllegalStateException("Cannot read the stack's payment asset", it) }
        checkNotNull(services.paymentAsset) { "Neither Remote Config nor the stack names a payment asset" }
        Timber.w("Waiting for the core to read the payment asset from the chain")

        return listed.filterNotNull().first()
    }

    override suspend operator fun invoke(): ChainWithAsset {
        val asset = asset()
        return ChainWithAsset(chain(), asset)
    }

    private fun assetId(): ChainAssetId {
        return when (testnetEnvironment) {
            TestnetEnvironment.NIGHTLY -> PUSD_PEOPLE_NIGHTLY
            TestnetEnvironment.PRODUCTION -> PUSD_PEOPLE_PRODUCTION
            TestnetEnvironment.TESTNET -> HOLLAR_PEOPLE_UNSTABLE
        }
    }
}
