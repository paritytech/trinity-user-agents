package io.paritytech.polkadotapp.feature_statement_store_impl.domain.sessions.codec

import io.paritytech.polkadotapp.common.data.encryption.MessageEncryption
import io.paritytech.polkadotapp.common.domain.model.X25519PublicKey
import io.paritytech.polkadotapp.feature_account_api.domain.model.SharedSecretDerivationDomain
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.CommunicationSessionId
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.SessionAccount
import kotlinx.coroutines.flow.Flow

fun interface IncomingTopicsProvider {
    fun topics(): Flow<List<IncomingTopicSpec>>

    interface Factory {
        fun multiDeviceTopics(
            localAccount: SessionAccount.Local,
            remoteAccount: SessionAccount.Remote,
            identityChatDomain: SharedSecretDerivationDomain,
        ): IncomingTopicsProvider

        fun singleTopic(
            topic: CommunicationSessionId,
            senderEncryptionPublicKey: X25519PublicKey?,
            encryption: MessageEncryption,
        ): IncomingTopicsProvider
    }
}
