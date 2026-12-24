package io.paritytech.polkadotapp.feature_statement_store_impl.domain.sessions

import io.paritytech.polkadotapp.common.data.encryption.MessageEncryption
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.utils.InformationSize
import io.paritytech.polkadotapp.feature_account_api.domain.model.MetaAccount
import io.paritytech.polkadotapp.feature_account_api.domain.model.SharedSecretDerivationDomain
import io.paritytech.polkadotapp.feature_statement_store_api.data.StatementStoreService
import io.paritytech.polkadotapp.feature_statement_store_api.data.encryption.CommunicationEncryption
import io.paritytech.polkadotapp.feature_statement_store_api.domain.CommunicationSession
import io.paritytech.polkadotapp.feature_statement_store_api.domain.CommunicationSessionCreator
import io.paritytech.polkadotapp.feature_statement_store_api.domain.MessageCompactor
import io.paritytech.polkadotapp.feature_statement_store_api.domain.StatementStoreMessageProver
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.ContactDeviceProvider
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.IncomingRequestResponsePolicy
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.PendingMessageReplacementPolicy
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.SessionAccount
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.SessionAccountParams
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.SessionSharedSecret
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.StatementLifetime
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.StatementStoreActivityReporting
import io.paritytech.polkadotapp.feature_statement_store_impl.data.StatementSubscriptionTracker
import io.paritytech.polkadotapp.feature_statement_store_impl.data.UntrackedStatementSubscriptions
import io.paritytech.polkadotapp.feature_statement_store_impl.data.encryption.MultiDeviceEnvelopeEncryption
import io.paritytech.polkadotapp.feature_statement_store_impl.data.encryption.toEnvelopeRecipients
import io.paritytech.polkadotapp.feature_statement_store_impl.data.encryption.toMessageEncryption
import io.paritytech.polkadotapp.feature_statement_store_impl.domain.sessions.codec.IncomingTopicsProvider
import io.paritytech.polkadotapp.feature_statement_store_impl.domain.sessions.codec.MultiDeviceOutgoingBodyBuilder
import io.paritytech.polkadotapp.feature_statement_store_impl.domain.sessions.codec.OutgoingBodyBuilder
import io.paritytech.polkadotapp.feature_statement_store_impl.domain.sessions.codec.RealIncomingStatementsStream
import io.paritytech.polkadotapp.feature_statement_store_impl.domain.sessions.codec.SingleRequestOutgoingBodyBuilder
import io.paritytech.polkadotapp.feature_statement_store_impl.domain.sessions.codec.StatementChannelCreator
import io.paritytech.polkadotapp.feature_statement_store_impl.domain.sessions.codec.StatementDecoder
import kotlinx.coroutines.CoroutineScope
import javax.inject.Inject

class CommunicationSessionCreatorFactory @Inject constructor(
    private val statementStoreService: StatementStoreService,
    private val proverFactory: StatementStoreMessageProver.Factory,
    private val channelCreator: StatementChannelCreator,
    private val envelopeEncryptionFactory: MultiDeviceEnvelopeEncryption.Factory,
    private val topicsProviderFactory: IncomingTopicsProvider.Factory,
    private val contactDeviceProvider: ContactDeviceProvider,
    private val encryptionFactory: CommunicationEncryption.Factory,
    private val statementSubscriptionTracker: StatementSubscriptionTracker,
) : CommunicationSessionCreator.Factory {
    override fun create(
        account: MetaAccount,
        activityReporting: StatementStoreActivityReporting,
    ): CommunicationSessionCreator {
        val prover = proverFactory.createKeyPairProver(account)
        return create(prover, activityReporting)
    }

    override fun create(
        prover: StatementStoreMessageProver,
        activityReporting: StatementStoreActivityReporting,
    ): CommunicationSessionCreator {
        return RealCommunicationSessionCreator(
            statementStoreService = statementStoreService,
            prover = prover,
            channelCreator = channelCreator,
            envelopeEncryptionFactory = envelopeEncryptionFactory,
            topicsProviderFactory = topicsProviderFactory,
            contactDeviceProvider = contactDeviceProvider,
            encryptionFactory = encryptionFactory,
            subscriptionTracker = when (activityReporting) {
                StatementStoreActivityReporting.Reported -> statementSubscriptionTracker
                StatementStoreActivityReporting.NotReported -> UntrackedStatementSubscriptions
            },
        )
    }
}

class RealCommunicationSessionCreator(
    private val statementStoreService: StatementStoreService,
    private val prover: StatementStoreMessageProver,
    private val channelCreator: StatementChannelCreator,
    private val envelopeEncryptionFactory: MultiDeviceEnvelopeEncryption.Factory,
    private val topicsProviderFactory: IncomingTopicsProvider.Factory,
    private val contactDeviceProvider: ContactDeviceProvider,
    private val encryptionFactory: CommunicationEncryption.Factory,
    private val subscriptionTracker: StatementSubscriptionTracker,
) : CommunicationSessionCreator {
    override fun createSession(
        scope: CoroutineScope,
        localAccount: SessionAccount.Local,
        remoteAccount: SessionAccount.Remote,
        encryption: CommunicationEncryption,
        maxStatementSize: InformationSize,
        compactor: MessageCompactor?,
        responsePolicy: IncomingRequestResponsePolicy,
        replacementPolicy: PendingMessageReplacementPolicy,
        statementLifetime: StatementLifetime,
    ): CommunicationSession {
        val topics = SessionTopics.forEcdhSession(localAccount, remoteAccount, encryption)
        val envelopeEncryption = buildEnvelopeEncryption(localAccount.accountId)

        val outgoingBuilder = SingleRequestOutgoingBodyBuilder(
            outgoingTopic = topics.outgoing,
            encryption = encryption,
            channelCreator = channelCreator,
        )

        val topicsProvider = topicsProviderFactory.singleTopic(
            topic = topics.incoming,
            senderEncryptionPublicKey = remoteAccount.publicKey,
            encryption = encryption,
        )

        return buildSession(
            scope = scope,
            topics = topics,
            encryption = encryption,
            envelopeEncryption = envelopeEncryption,
            outgoingBuilder = outgoingBuilder,
            topicsProvider = topicsProvider,
            peerDevices = { contactDeviceProvider.getDevices(remoteAccount.accountId).toEnvelopeRecipients() },
            maxStatementSize = maxStatementSize,
            compactor = compactor,
            responsePolicy = responsePolicy,
            replacementPolicy = replacementPolicy,
            statementLifetime = statementLifetime,
        )
    }

    override suspend fun createMultiDeviceSession(
        scope: CoroutineScope,
        localAccount: SessionAccount.Local,
        remoteAccount: SessionAccount.Remote,
        perDeviceEncryption: CommunicationEncryption,
        identityChatDomain: SharedSecretDerivationDomain,
        maxStatementSize: InformationSize,
        compactor: MessageCompactor?,
        responsePolicy: IncomingRequestResponsePolicy,
        replacementPolicy: PendingMessageReplacementPolicy,
    ): CommunicationSession {
        val topics = SessionTopics.forEcdhSession(localAccount, remoteAccount, perDeviceEncryption)
        val envelopeEncryption = buildEnvelopeEncryption(localAccount.accountId)

        val outgoingBuilder = MultiDeviceOutgoingBodyBuilder(
            outgoingTopic = topics.outgoing,
            encryption = perDeviceEncryption,
            envelopeEncryption = envelopeEncryption,
            remoteAccountId = remoteAccount.accountId,
            contactDeviceProvider = contactDeviceProvider,
            channelCreator = channelCreator,
        )

        val topicsProvider = topicsProviderFactory.multiDeviceTopics(
            localAccount = localAccount,
            remoteAccount = remoteAccount,
            identityChatDomain = identityChatDomain,
        )

        return buildSession(
            scope = scope,
            topics = topics,
            encryption = perDeviceEncryption,
            envelopeEncryption = envelopeEncryption,
            outgoingBuilder = outgoingBuilder,
            topicsProvider = topicsProvider,
            peerDevices = { contactDeviceProvider.getDevices(remoteAccount.accountId).toEnvelopeRecipients() },
            maxStatementSize = maxStatementSize,
            compactor = compactor,
            responsePolicy = responsePolicy,
            replacementPolicy = replacementPolicy,
            statementLifetime = StatementLifetime.Permanent,
        )
    }

    override fun createSharedSecretSession(
        scope: CoroutineScope,
        localAccountId: AccountId,
        remoteAccountId: AccountId,
        sharedSecret: SessionSharedSecret,
        maxStatementSize: InformationSize,
        statementLifetime: StatementLifetime,
    ): CommunicationSession {
        val topics = SessionTopics(
            sharedSecret = sharedSecret,
            local = SessionAccountParams(localAccountId, pin = null),
            remote = SessionAccountParams(remoteAccountId, pin = null),
        )
        val encryption = sharedSecret.toMessageEncryption()

        val outgoingBuilder = SingleRequestOutgoingBodyBuilder(
            outgoingTopic = topics.outgoing,
            encryption = encryption,
            channelCreator = channelCreator,
        )

        val topicsProvider = topicsProviderFactory.singleTopic(
            topic = topics.incoming,
            senderEncryptionPublicKey = null,
            encryption = encryption,
        )

        return buildSession(
            scope = scope,
            topics = topics,
            encryption = encryption,
            envelopeEncryption = buildEnvelopeEncryption(localAccountId),
            outgoingBuilder = outgoingBuilder,
            topicsProvider = topicsProvider,
            peerDevices = { emptyList() },
            maxStatementSize = maxStatementSize,
            compactor = null,
            responsePolicy = IncomingRequestResponsePolicy.Always,
            replacementPolicy = PendingMessageReplacementPolicy.AlwaysKeep,
            statementLifetime = statementLifetime,
        )
    }

    private fun buildEnvelopeEncryption(
        localAccountId: AccountId
    ): MultiDeviceEnvelopeEncryption = envelopeEncryptionFactory.create(
        ourStatementAccountId = localAccountId
    )

    private fun buildSession(
        scope: CoroutineScope,
        topics: SessionTopics,
        encryption: MessageEncryption,
        envelopeEncryption: MultiDeviceEnvelopeEncryption,
        outgoingBuilder: OutgoingBodyBuilder,
        topicsProvider: IncomingTopicsProvider,
        peerDevices: suspend () -> List<MultiDeviceEnvelopeEncryption.Recipient>,
        maxStatementSize: InformationSize,
        compactor: MessageCompactor?,
        responsePolicy: IncomingRequestResponsePolicy,
        replacementPolicy: PendingMessageReplacementPolicy,
        statementLifetime: StatementLifetime,
    ): CommunicationSession {
        val decoder = StatementDecoder(
            encryption = encryption,
            envelopeEncryption = envelopeEncryption,
            peerDevices = peerDevices,
        )

        val incomingStream = RealIncomingStatementsStream(
            topicsProvider = topicsProvider,
            statementStoreService = statementStoreService,
            prover = prover,
            decoder = decoder,
            subscriptionTracker = subscriptionTracker,
        )

        val transport = RealCommunicationTransport(
            outgoingTopic = topics.outgoing,
            outgoingBuilder = outgoingBuilder,
            incomingStream = incomingStream,
            decoder = decoder,
            statementStoreService = statementStoreService,
            prover = prover,
        )

        return RealCommunicationSession(
            topics = topics,
            communicationTransport = transport,
            encryption = encryption,
            maxStatementSize = maxStatementSize,
            compactor = compactor,
            responsePolicy = responsePolicy,
            replacementPolicy = replacementPolicy,
            statementLifetime = statementLifetime,
            scope = scope,
        )
    }
}
