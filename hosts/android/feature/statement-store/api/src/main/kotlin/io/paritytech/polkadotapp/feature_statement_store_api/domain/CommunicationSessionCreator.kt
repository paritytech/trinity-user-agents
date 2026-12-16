package io.paritytech.polkadotapp.feature_statement_store_api.domain

import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.utils.InformationSize
import io.paritytech.polkadotapp.feature_account_api.domain.model.MetaAccount
import io.paritytech.polkadotapp.feature_account_api.domain.model.SharedSecretDerivationDomain
import io.paritytech.polkadotapp.feature_statement_store_api.data.encryption.CommunicationEncryption
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.IncomingRequestResponsePolicy
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.PendingMessageReplacementPolicy
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.SessionAccount
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.SessionSharedSecret
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.StatementLifetime
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.StatementStoreActivityReporting
import kotlinx.coroutines.CoroutineScope

/**
 * Creates [CommunicationSession]s for pairwise messaging (SSO, video-game signalling,
 * chat). Supports both single-device and multi-device wire formats via separate
 * factory methods — callers work against the same [CommunicationSession] type regardless.
 *
 * Transitions between single- and multi-device modes are handled by destroying the old
 * session and creating a new one via the appropriate method.
 */
interface CommunicationSessionCreator {
    interface Factory {
        fun create(account: MetaAccount, activityReporting: StatementStoreActivityReporting): CommunicationSessionCreator

        /**
         * Sessions sign outgoing statements with [prover] instead of the account's own key.
         * Addressing (topics, envelopes) still comes from the `SessionAccount`s passed per session.
         */
        fun create(
            prover: StatementStoreMessageProver,
            activityReporting: StatementStoreActivityReporting,
        ): CommunicationSessionCreator
    }

    /**
     * Subscribes to one identity topic and sends plain [Statement]s on it.
     * Incoming side also accepts multi-device envelopes (unwrapped with the identity
     * keypair).
     */
    fun createSession(
        scope: CoroutineScope,
        localAccount: SessionAccount.Local,
        remoteAccount: SessionAccount.Remote,
        encryption: CommunicationEncryption,
        maxStatementSize: InformationSize,
        compactor: MessageCompactor? = null,
        responsePolicy: IncomingRequestResponsePolicy = IncomingRequestResponsePolicy.Always,
        replacementPolicy: PendingMessageReplacementPolicy = PendingMessageReplacementPolicy.AlwaysKeep,
        statementLifetime: StatementLifetime = StatementLifetime.Permanent,
    ): CommunicationSession

    fun createSharedSecretSession(
        scope: CoroutineScope,
        localAccountId: AccountId,
        remoteAccountId: AccountId,
        sharedSecret: SessionSharedSecret,
        maxStatementSize: InformationSize,
        statementLifetime: StatementLifetime,
    ): CommunicationSession

    /**
     * Subscribes to the identity topic + all per-device topics of the remote peer and
     * sends per-device envelope-wrapped [Statement]s. Incoming side also accepts plain
     * single-device messages.
     */
    suspend fun createMultiDeviceSession(
        scope: CoroutineScope,
        localAccount: SessionAccount.Local,
        remoteAccount: SessionAccount.Remote,
        perDeviceEncryption: CommunicationEncryption,
        identityChatDomain: SharedSecretDerivationDomain,
        maxStatementSize: InformationSize,
        compactor: MessageCompactor? = null,
        responsePolicy: IncomingRequestResponsePolicy = IncomingRequestResponsePolicy.Always,
        replacementPolicy: PendingMessageReplacementPolicy = PendingMessageReplacementPolicy.AlwaysKeep,
    ): CommunicationSession
}
