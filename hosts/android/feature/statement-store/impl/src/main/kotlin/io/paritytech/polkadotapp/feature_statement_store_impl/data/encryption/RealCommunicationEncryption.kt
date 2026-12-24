package io.paritytech.polkadotapp.feature_statement_store_impl.data.encryption

import io.paritytech.polkadotapp.common.data.encryption.MessageEncryption
import io.paritytech.polkadotapp.common.domain.model.X25519PublicKey
import io.paritytech.polkadotapp.common.domain.model.X25519SharedSecret
import io.paritytech.polkadotapp.feature_statement_store_api.data.encryption.CommunicationEncryption
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.SessionSharedSecret

internal class RealCommunicationEncryption(
    override val localPublicKey: X25519PublicKey,
    override val sharedSecret: X25519SharedSecret,
) : CommunicationEncryption {
    private val messageEncryption: MessageEncryption = SessionSharedSecret.fromX25519(sharedSecret).toMessageEncryption()

    override fun encrypt(plainMessage: ByteArray): ByteArray = messageEncryption.encrypt(plainMessage)

    override fun decrypt(encrypted: ByteArray): ByteArray = messageEncryption.decrypt(encrypted)
}
