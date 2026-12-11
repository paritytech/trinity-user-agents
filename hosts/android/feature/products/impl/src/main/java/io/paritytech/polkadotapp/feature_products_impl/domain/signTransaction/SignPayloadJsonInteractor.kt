package io.paritytech.polkadotapp.feature_products_impl.domain.signTransaction

import com.google.gson.Gson
import dagger.assisted.Assisted
import dagger.assisted.AssistedFactory
import dagger.assisted.AssistedInject
import io.novasama.substrate_sdk_android.extensions.toHexString
import io.novasama.substrate_sdk_android.runtime.definitions.types.fromByteArray
import io.novasama.substrate_sdk_android.runtime.definitions.types.generics.EraType
import io.novasama.substrate_sdk_android.runtime.definitions.types.generics.GenericCall
import io.paritytech.polkadotapp.chains.multiNetwork.ChainRegistry
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.ChainId
import io.paritytech.polkadotapp.chains.multiNetwork.getChainIdByGenesisHashOrThrow
import io.paritytech.polkadotapp.chains.multiNetwork.getRuntime
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_products_impl.model.signing.SignerPayloadJson
import io.paritytech.polkadotapp.feature_transactions.api.di.ExtrinsicSerializer
import java.math.BigInteger

class SignPayloadJsonInteractor @AssistedInject constructor(
    @Assisted private val payload: SignerPayloadJson<*>,
    @Assisted private val signingSource: ProductSigningSource,
    @param:ExtrinsicSerializer private val extrinsicSerializerGson: Gson,
    private val chainRegistry: ChainRegistry,
) : TransactionSignInteractor {
    @AssistedFactory
    interface Factory {
        fun create(payload: SignerPayloadJson<*>, signingSource: ProductSigningSource): SignPayloadJsonInteractor
    }

    override val account get() = signingSource.resolveAccount()

    override suspend fun parseSigningContent(): Result<ParsedSigningContent> = runCatching {
        val chainId = chainId()
        val runtime = chainRegistry.getRuntime(chainId)

        val call = GenericCall.fromByteArray(runtime, payload.method)

        ParsedSigningContent.Transaction(call)
    }

    override suspend fun humanReadableRepresentation(): Result<String> = runCatching {
        val parsedExtrinsic = payload.toParsedExtrinsic()
        extrinsicSerializerGson.toJson(parsedExtrinsic)
    }

    private suspend fun <Signer> SignerPayloadJson<Signer>.toParsedExtrinsic(): DAppParsedExtrinsic<Signer> {
        val chainId = chainId()
        val runtime = chainRegistry.getRuntime(chainId)

        val call = GenericCall.fromByteArray(runtime, method)

        return DAppParsedExtrinsic(
            account = account,
            nonce = nonce.hexBytesToBigInteger(),
            specVersion = specVersion.hexToInt(),
            transactionVersion = transactionVersion.hexToInt(),
            genesisHash = genesisHash,
            blockHash = blockHash,
            era = EraType.fromByteArray(runtime, era),
            tip = tip.hexBytesToBigInteger(),
            call = call,
            metadataHash = metadataHash,
            assetId = assetId,
        )
    }

    private fun ByteArray.hexBytesToBigInteger(): BigInteger {
        return BigInteger(toHexString(withPrefix = false), 16)
    }

    private fun ByteArray.hexToInt(): Int {
        return toHexString(withPrefix = false).toInt(16)
    }

    private suspend fun chainId(): ChainId {
        return chainRegistry.getChainIdByGenesisHashOrThrow(payload.genesisHash.toDataByteArray())
    }
}
