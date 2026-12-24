package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.paritytech.polkadotapp.common.data.stack.StackServicesProvider
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.feature_transactions.api.data.TransactionExtensionVersions
import uniffi.truapi.ChainExtensionVersion
import uniffi.truapi.ExtensionVersionMap
import javax.inject.Inject

/**
 * The extension versions the host builds each chain's transactions with. The core keeps the first answer until the app
 * is started again, so the genesis hashes are the stack's: after the stack moves, the chain registry gives the old ones
 * until the chain sync writes the new.
 */
class TrUAPIExtensionVersions @Inject constructor(
    private val transactionExtensionVersions: TransactionExtensionVersions,
    private val stackServices: StackServicesProvider,
) {
    suspend fun resolve(): Result<ExtensionVersionMap> =
        stackServices.services().flatMap { services ->
            val genesisHashes = services.chains.associate { chain -> chain.chainId to chain.genesisHash }

            transactionExtensionVersions.forGeneralTransactionChains().mapCatching { versions ->
                val chains = versions.map { (chainId, extensionVersion) ->
                    ChainExtensionVersion(genesisHashes.getValue(chainId), extensionVersion.toUByte())
                }
                ExtensionVersionMap(chains = chains)
            }
        }
}
