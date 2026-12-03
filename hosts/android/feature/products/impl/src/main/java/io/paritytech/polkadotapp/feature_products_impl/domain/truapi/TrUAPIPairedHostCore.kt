package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.paritytech.polkadotapp.feature_products_api.domain.sso.PairedHostCore
import uniffi.truapi.PairingProposalMetadata
import uniffi.truapi.SsoAccountHolderService
import javax.inject.Inject

class TrUAPIPairedHostCore @Inject constructor(
    private val runtimeProvider: TrUAPIHostRuntimeProvider,
) : PairedHostCore {
    override suspend fun openService(
        ownStatementAccountId: ByteArray,
        ownEncryptionPublicKey: ByteArray,
        pairedHost: PairingProposalMetadata,
    ): Result<SsoAccountHolderService> = runtimeProvider.runtime()
        .mapCatching { it.openSsoService(ownStatementAccountId, ownEncryptionPublicKey, pairedHost) }

    override suspend fun disconnectMessage(): Result<ByteArray> = runtimeProvider.runtime()
        .map { it.prepareDisconnectRequest() }
}
