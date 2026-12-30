package io.paritytech.polkadotapp.feature_device_sync_impl.domain.session

import io.paritytech.polkadotapp.chains.multiNetwork.ChainRegistry
import io.paritytech.polkadotapp.common.data.memory.SingleValueCache
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.utils.CollectionDiffer
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.Identifiable
import io.paritytech.polkadotapp.common.utils.InformationSize.Companion.kilobytes
import io.paritytech.polkadotapp.common.utils.childScope
import io.paritytech.polkadotapp.common.utils.diffed
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.mapList
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_sso_api.domain.PairedHosts
import io.paritytech.polkadotapp.feature_sso_api.domain.accountId
import io.paritytech.polkadotapp.feature_sso_api.domain.deviceId
import io.paritytech.polkadotapp.feature_sso_api.domain.publicKey
import io.paritytech.polkadotapp.feature_statement_store_api.data.encryption.CommunicationEncryption
import io.paritytech.polkadotapp.feature_statement_store_api.domain.CommunicationSessionCreator
import io.paritytech.polkadotapp.feature_statement_store_api.domain.OurDeviceKeypairProvider
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.SessionAccount
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.StatementStoreActivityReporting
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.update
import uniffi.truapi.PairedHost
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class DevicesSessionManager @Inject constructor(
    sessionCreatorFactory: CommunicationSessionCreator.Factory,
    private val communicationEncryptionFactory: CommunicationEncryption.Factory,
    private val ourDeviceKeypairProvider: OurDeviceKeypairProvider,
    accountRepository: AccountRepository,
    chainRegistry: ChainRegistry,
    private val pairedHosts: PairedHosts,
    dispatchers: CoroutineDispatchers,
) : CoroutineScope {
    private companion object {
        private val MAX_STATEMENT_SIZE = 2.kilobytes
    }

    override val coroutineContext = dispatchers.io + SupervisorJob()

    private val sessionsFlow = MutableStateFlow<Map<AccountId, OwnDeviceSession>>(emptyMap())

    private val localSession = SingleValueCache {
        val wallet = accountRepository.getWalletAccount()
        val account = SessionAccount.Local(accountId = wallet.accountIdIn(chainRegistry.peopleChain()), pin = null)
        val creator = sessionCreatorFactory.create(wallet, StatementStoreActivityReporting.NotReported)
        creator to account
    }

    fun startSubscriptions() {
        pairedHosts.observe()
            .mapList(::DiffablePeer)
            .diffed()
            .onEach(::applyDiff)
            .launchIn(this)
    }

    fun observeSessions(): Flow<List<OwnDeviceSession>> =
        sessionsFlow.map { it.values.toList() }

    private suspend fun applyDiff(diff: CollectionDiffer.Diff<DiffablePeer>) {
        val added = diff.added.mapNotNull { createSession(it.host).getOrNull() }
            .associateBy(OwnDeviceSession::statementAccountId)
        val replacedIds = added.keys + diff.removed.map { it.host.peer.accountId }

        replacedIds.forEach { sessionsFlow.value[it]?.dispose() }

        sessionsFlow.update { current -> (current - replacedIds) + added }
    }

    private suspend fun createSession(host: PairedHost) = runCancellableCatching {
        val (sessionCreator, localAccount) = localSession()
        val peerPublicKey = host.peer.publicKey

        val encryption = communicationEncryptionFactory.createEncryption(
            localKeypair = ourDeviceKeypairProvider.get(),
            peerPublicKey = peerPublicKey,
        )

        val remoteAccount = SessionAccount.Remote(
            accountId = host.peer.accountId,
            pin = null,
            publicKey = peerPublicKey,
        )

        val scope = childScope(supervised = true)
        val communicationSession = sessionCreator.createSession(
            scope = scope,
            localAccount = localAccount,
            remoteAccount = remoteAccount,
            encryption = encryption,
            maxStatementSize = MAX_STATEMENT_SIZE,
        )

        OwnDeviceSession(host = host, communicationSession = communicationSession, scope = scope)
    }.logFailure("DevicesSessionManager: failed to create session for device ${host.deviceId}")

    private class DiffablePeer(val host: PairedHost) : Identifiable {
        override val identifier: String = host.deviceId
    }
}
