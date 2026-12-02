package io.paritytech.polkadotapp.feature_products_api.domain.sso

import uniffi.truapi.PairingProposalMetadata
import uniffi.truapi.SsoAccountHolderService

/** The core that answers paired hosts, as the feature that owns their transport reaches it. */
interface PairedHostCore {
    /**
     * Binds one paired host to the active wallet. Fails unless both keys, the ones the transport answers that
     * host with, are that wallet's own. The confirmations its requests raise name [pairedHost].
     */
    suspend fun openService(
        ownStatementAccountId: ByteArray,
        ownEncryptionPublicKey: ByteArray,
        pairedHost: PairingProposalMetadata,
    ): Result<SsoAccountHolderService>

    /** The message that tells a paired host the wallet is ending their session. */
    suspend fun disconnectMessage(): Result<ByteArray>
}
