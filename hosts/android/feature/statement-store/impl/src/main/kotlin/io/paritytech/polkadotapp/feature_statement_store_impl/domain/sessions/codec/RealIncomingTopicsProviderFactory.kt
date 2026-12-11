package io.paritytech.polkadotapp.feature_statement_store_impl.domain.sessions.codec

import io.paritytech.polkadotapp.common.data.encryption.MessageEncryption
import io.paritytech.polkadotapp.common.domain.model.X25519PublicKey
import io.paritytech.polkadotapp.feature_account_api.domain.model.SharedSecretDerivationDomain
import io.paritytech.polkadotapp.feature_statement_store_api.data.encryption.CommunicationEncryption
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.CommunicationSessionId
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.ContactDeviceProvider
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.SessionAccount
import io.paritytech.polkadotapp.feature_statement_store_impl.domain.sessions.SessionTopics
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map
import javax.inject.Inject

class RealIncomingTopicsProviderFactory @Inject constructor(
    private val contactDeviceProvider: ContactDeviceProvider,
    private val encryptionFactory: CommunicationEncryption.Factory
) : IncomingTopicsProvider.Factory {
    override fun multiDeviceTopics(
        localAccount: SessionAccount.Local,
        remoteAccount: SessionAccount.Remote,
        identityChatDomain: SharedSecretDerivationDomain,
    ): IncomingTopicsProvider = IncomingTopicsProvider {
        contactDeviceProvider.observeDevices(remoteAccount.accountId).map { contactDevices ->
            contactDevices.map { device ->
                val deviceRemote = SessionAccount.Remote(
                    accountId = device.statementAccountId,
                    pin = remoteAccount.pin,
                    publicKey = device.encryptionPublicKey,
                )
                val perPeerDeviceEncryption = encryptionFactory.create(
                    domain = identityChatDomain,
                    peerPublicKey = device.encryptionPublicKey,
                )
                val topic = SessionTopics.forEcdhSession(localAccount, deviceRemote, perPeerDeviceEncryption).incoming
                IncomingTopicSpec(
                    topic = topic,
                    senderEncryptionPublicKey = device.encryptionPublicKey,
                    encryption = perPeerDeviceEncryption,
                )
            }
        }
    }

    override fun singleTopic(
        topic: CommunicationSessionId,
        senderEncryptionPublicKey: X25519PublicKey?,
        encryption: MessageEncryption,
    ): IncomingTopicsProvider {
        val spec = IncomingTopicSpec(
            topic = topic,
            senderEncryptionPublicKey = senderEncryptionPublicKey,
            encryption = encryption,
        )
        return IncomingTopicsProvider { flowOf(listOf(spec)) }
    }
}
