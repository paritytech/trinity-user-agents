package io.paritytech.polkadotapp.feature_device_sync_impl.domain

import io.paritytech.polkadotapp.chains.multiNetwork.ChainRegistry
import io.paritytech.polkadotapp.chains.multiNetwork.KnownChains
import io.paritytech.polkadotapp.common.data.storage.DatabaseWriteLock
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.utils.CollectionDiffer
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.childScope
import io.paritytech.polkadotapp.common.utils.diffed
import io.paritytech.polkadotapp.common.utils.mapListNotNull
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_device_sync_api.domain.DeviceSyncCoordinator
import io.paritytech.polkadotapp.feature_device_sync_impl.data.storage.SyncUpdateIdProvider
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.DeviceSyncEngine
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.LocalSyncTrigger
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SyncEntityApplier
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SyncEntityCollector
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.fileTransfer.SyncFileTransfer
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.session.DevicesSessionManager
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.session.OwnDeviceSession
import io.paritytech.polkadotapp.feature_sso_api.domain.OwnDevicesJournal
import io.paritytech.polkadotapp.tools_media_connection_api.domain.PeerChannelFactory
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.update
import timber.log.Timber
import javax.inject.Inject
import javax.inject.Singleton

/** Spawns a [DeviceSyncEngine] per [OwnDeviceSession] (disposes on removal). */
@Singleton
class RealDeviceSyncCoordinator @Inject constructor(
    private val devicesSessionManager: DevicesSessionManager,
    private val peerChannelFactory: PeerChannelFactory,
    private val accountRepository: AccountRepository,
    private val chainRegistry: ChainRegistry,
    private val knownChains: KnownChains,
    private val ownDevicesJournal: OwnDevicesJournal,
    private val syncUpdateIdProvider: SyncUpdateIdProvider,
    private val collectors: List<@JvmSuppressWildcards SyncEntityCollector>,
    private val applier: SyncEntityApplier,
    private val localSyncTrigger: LocalSyncTrigger,
    private val fileTransferFactory: SyncFileTransfer.Factory,
    private val databaseWriteLock: DatabaseWriteLock,
    dispatchers: CoroutineDispatchers,
) : DeviceSyncCoordinator, CoroutineScope {
    override val coroutineContext = dispatchers.io + SupervisorJob()

    private val engines = MutableStateFlow<Map<String, DeviceSyncEngine>>(emptyMap())

    override fun startSubscriptions() {
        Timber.i("DeviceSyncCoordinator: starting")
        devicesSessionManager.startSubscriptions()

        devicesSessionManager.observeSessions()
            .mapListNotNull { it.getIfSyncableOrNull() }
            .diffed()
            .onEach(::applyDiff)
            .launchIn(this)
    }

    private suspend fun applyDiff(diff: CollectionDiffer.Diff<OwnDeviceSession>) {
        // Removed devices go first, and each engine has stopped writing before its checkpoints go: a device that
        // pairs again on the same statement account must sync from the start.
        diff.removed.forEach { session ->
            engines.value[session.identifier]?.dispose()
            engines.update { it - session.identifier }
            ownDevicesJournal.forget(session.statementAccountId)

            Timber.d("Device ${session.host.metadata.hostName}-${session.identifier} stopped sync")
        }

        val ourStatementAccountId = ourStatementAccountId()

        diff.added.forEach { session ->
            Timber.d("Device ${session.host.metadata.hostName}-${session.identifier} started sync")
            val engineScope = childScope(supervised = true)
            val engine = DeviceSyncEngine(
                ourStatementAccountId = ourStatementAccountId,
                session = session,
                peerChannelFactory = peerChannelFactory,
                ownDevicesJournal = ownDevicesJournal,
                updateIdProvider = syncUpdateIdProvider,
                collectors = collectors,
                applier = applier,
                localSyncTrigger = localSyncTrigger,
                fileTransferFactory = fileTransferFactory,
                databaseWriteLock = databaseWriteLock,
                scope = engineScope,
            )
            engine.start()
            engines.update { it + (session.identifier to engine) }
        }
    }

    private suspend fun ourStatementAccountId(): AccountId {
        val walletAccount = accountRepository.getWalletAccount()
        return walletAccount.accountIdIn(chainRegistry.getChain(knownChains.people))
    }

    private fun OwnDeviceSession.getIfSyncableOrNull() = takeIf { host.metadata.hostName == SYNCABLE_HOST_NAME }

    private companion object {
        private const val SYNCABLE_HOST_NAME = "Polkadot Desktop"
    }
}
