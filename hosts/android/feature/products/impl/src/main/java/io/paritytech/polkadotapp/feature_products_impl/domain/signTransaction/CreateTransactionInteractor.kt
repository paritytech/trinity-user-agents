package io.paritytech.polkadotapp.feature_products_impl.domain.signTransaction

import com.google.gson.Gson
import dagger.assisted.Assisted
import dagger.assisted.AssistedFactory
import dagger.assisted.AssistedInject
import io.novasama.substrate_sdk_android.runtime.RuntimeSnapshot
import io.novasama.substrate_sdk_android.runtime.definitions.types.fromByteArray
import io.novasama.substrate_sdk_android.runtime.definitions.types.generics.GenericCall
import io.paritytech.polkadotapp.chains.multiNetwork.ChainRegistry
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.ChainId
import io.paritytech.polkadotapp.chains.multiNetwork.getChainIdByGenesisHashOrThrow
import io.paritytech.polkadotapp.chains.multiNetwork.getRuntime
import io.paritytech.polkadotapp.feature_products_impl.model.signing.SigningAccount
import io.paritytech.polkadotapp.feature_products_impl.model.signing.createTransaction.TxPayload
import io.paritytech.polkadotapp.feature_transactions.api.data.extensions.DecodedTransactionExtensionValue
import io.paritytech.polkadotapp.feature_transactions.api.data.extensions.TxPayloadExtensionsResolver
import io.paritytech.polkadotapp.feature_transactions.api.di.ExtrinsicSerializer
import io.paritytech.polkadotapp.feature_transactions.api.domain.model.SignedTransactionOrigin
import io.paritytech.polkadotapp.feature_transactions.api.domain.model.TransactionOrigin

class CreateTransactionInteractor @AssistedInject constructor(
    @Assisted private val payload: TxPayload<*>,
    @Assisted private val signingSource: ProductSigningSource,
    @param:ExtrinsicSerializer private val extrinsicSerializerGson: Gson,
    private val chainRegistry: ChainRegistry,
    private val extensionsResolver: TxPayloadExtensionsResolver,
) : TransactionSignInteractor {
    @AssistedFactory
    interface Factory {
        fun create(payload: TxPayload<*>, signingSource: ProductSigningSource): CreateTransactionInteractor
    }

    override val account: SigningAccount get() = signingSource.resolveAccount()

    override suspend fun parseSigningContent(): Result<ParsedSigningContent> = runCatching {
        val runtime = runtime()
        val call = GenericCall.fromByteArray(runtime, payload.callData.value)
        ParsedSigningContent.Transaction(call)
    }

    override suspend fun humanReadableRepresentation(): Result<String> = runCatching {
        val runtime = runtime()
        val origin = resolveTransactionOrigin().getOrThrow()
        val resolved = resolveExtensions(origin).getOrThrow()
        val call = GenericCall.fromByteArray(runtime, payload.callData.value)
        val view = createTransactionHumanReadable(call, resolved.allRequestedExtensions)
        extrinsicSerializerGson.toJson(view)
    }

    private suspend fun resolveTransactionOrigin(): Result<TransactionOrigin> {
        return signingSource.createTransactionOrigin()
    }

    private suspend fun resolveExtensions(origin: TransactionOrigin): Result<TxPayloadExtensionsResolver.Resolved> {
        return extensionsResolver.resolve(
            extensions = payload.extensions,
            txExtVersion = payload.txExtVersion,
            chainId = chainId(),
            isSigned = origin is SignedTransactionOrigin,
        )
    }

    private suspend fun runtime(): RuntimeSnapshot = chainRegistry.getRuntime(chainId())

    private suspend fun chainId(): ChainId {
        return chainRegistry.getChainIdByGenesisHashOrThrow(payload.genesisHash)
    }
}

private fun createTransactionHumanReadable(
    call: GenericCall.Instance,
    extensions: List<DecodedTransactionExtensionValue>,
): Map<String, Any?> = mapOf(
    "call" to call,
    "extensions" to extensions,
)
