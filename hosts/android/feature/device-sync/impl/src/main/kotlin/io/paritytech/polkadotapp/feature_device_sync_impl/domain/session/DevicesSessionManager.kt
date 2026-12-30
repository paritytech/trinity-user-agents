package io.paritytech.polkadotapp.feature_device_sync_impl.domain.session

import io.paritytech.polkadotapp.chains.multiNetwork.ChainRegistry
import io.paritytech.polkadotapp.common.data.memory.SingleValueCache
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.InformationSize.Companion.kilobytes
import io.paritytech.polkadotapp.common.utils.childScope
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_sso_api.domain.PairedHosts
import io.paritytech.polkadotapp.feature_sso_api.domain.accountId
import io.paritytech.polkadotapp.feature_sso_api.domain.deviceId
import io.paritytech.polkadotapp.feature_sso_api.domain.publicKey
import io.paritytech.polkadotapp.feature_statement_store_api.data.encryption.CommunicationEncryption
import io.paritytech.polkadotapp.feature_statement_store_api.domain.CommunicationSessionCreator
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.SessionAccount
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.StatementStoreActivityReporting
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.onEach
import uniffi.truapi.PairedHost
import uniffi.truapi.PairingId
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class DevicesSessionManager @Inject constructor(
    sessionCreatorFactory: CommunicationSessionCreator.Factory,
    private val communicationEncryptionFactory: CommunicationEncryption.Factory,
    accountRepository: AccountRepository,
    chainRegistry: ChainRegistry,
    private val pairedHosts: PairedHosts,
    dispatchers: CoroutineDispatchers,
) : CoroutineScope {
    private companion object {
        private val MAX_STATEMENT_SIZE = 2.kilobytes
    }

    override val coroutineContext = dispatchers.io + SupervisorJob()

    private val sessionsFlow = MutableStateFlow<Map<PairingId, OwnDeviceSession>>(emptyMap())

    private val localSession = SingleValueCache {
        val wallet = accountRepository.getWalletAccount()
        val account = SessionAccount.Local(accountId = wallet.accountIdIn(chainRegistry.peopleChain()), pin = null)
        val creator = sessionCreatorFactory.create(wallet, StatementStoreActivityReporting.NotReported)
        creator to account
    }

    fun startSubscriptions() {
        pairedHosts.observe()
            .onEach(::updateSessions)
            .launchIn(this)
    }

    fun observeSessions(): Flow<List<OwnDeviceSession>> =
        sessionsFlow.map { it.values.toList() }

    private suspend fun updateSessions(hosts: List<PairedHost>) {
        val current = sessionsFlow.value
        val next = hosts.mapNotNull { host ->
            current[host.pairingId] ?: createSession(host).getOrNull()
        }.associateBy { it.host.pairingId }

        (current.keys - next.keys).forEach { current.getValue(it).dispose() }
        sessionsFlow.value = next
    }

    private suspend fun createSession(host: PairedHost) = runCancellableCatching {
        val (sessionCreator, localAccount) = localSession()
        val peerPublicKey = host.peer.publicKey

        val encryption = communicationEncryptionFactory.createWithDeviceKeypair(peerPublicKey)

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
}
