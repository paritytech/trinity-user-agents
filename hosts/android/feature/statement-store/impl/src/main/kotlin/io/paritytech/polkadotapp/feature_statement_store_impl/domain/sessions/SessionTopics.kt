package io.paritytech.polkadotapp.feature_statement_store_impl.domain.sessions

import io.paritytech.polkadotapp.common.utils.blake2b256
import io.paritytech.polkadotapp.feature_statement_store_api.data.encryption.CommunicationEncryption
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.CommunicationSessionId
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.SessionAccount
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.SessionAccountParams
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.SessionSharedSecret
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.createSessionIdParams
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.toSessionAccountParams

private val SESSION_PREFIX = "session".toByteArray(Charsets.UTF_8)

class SessionTopics(
    private val sharedSecret: SessionSharedSecret,
    local: SessionAccountParams,
    remote: SessionAccountParams,
) {
    companion object {
        fun forEcdhSession(
            local: SessionAccount,
            remote: SessionAccount,
            encryption: CommunicationEncryption,
        ): SessionTopics = SessionTopics(
            sharedSecret = SessionSharedSecret.fromX25519(encryption.sharedSecret),
            local = local.toSessionAccountParams(),
            remote = remote.toSessionAccountParams(),
        )
    }

    private val outgoingParams = createSessionIdParams(local, remote)
    private val incomingParams = createSessionIdParams(remote, local)

    val outgoing: CommunicationSessionId = outgoingValue(SESSION_PREFIX)
    val incoming: CommunicationSessionId = incomingValue(SESSION_PREFIX)

    fun outgoingValue(salt: ByteArray): ByteArray = sharedValue(salt, outgoingParams)

    fun incomingValue(salt: ByteArray): ByteArray = sharedValue(salt, incomingParams)

    private fun sharedValue(salt: ByteArray, params: ByteArray): ByteArray {
        return (salt + params).blake2b256(sharedSecret.bytes.value)
    }
}
