package io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.session

import io.paritytech.polkadotapp.common.data.time.TimeProvider
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.utils.childScope
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferRequestId
import io.paritytech.polkadotapp.feature_device_sync_impl.data.signaling.SyncPeerChannelSignaling
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.DeviceTransferConstants
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.DeviceTransferSeed
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.DeviceTransferSeedProvider
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.session.DeviceTransferRole
import io.paritytech.polkadotapp.feature_statement_store_api.domain.CommunicationSessionCreator
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.StatementLifetime
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.StatementStoreActivityReporting
import io.paritytech.polkadotapp.tools_media_connection_api.domain.PeerChannelFactory
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import javax.inject.Inject

class DeviceTransferSessionFactory @Inject constructor(
    private val seedProvider: DeviceTransferSeedProvider,
    private val accountRepository: AccountRepository,
    private val sessionCreatorFactory: CommunicationSessionCreator.Factory,
    private val peerChannelFactory: PeerChannelFactory,
    private val timeProvider: TimeProvider,
) {
    suspend fun create(
        requestId: DeviceTransferRequestId,
        role: DeviceTransferRole,
        parentScope: CoroutineScope,
    ): Result<DeviceTransferSession> {
        return seedProvider.get().flatMap { seed ->
            runCancellableCatching { createSession(seed, requestId, role, parentScope) }
        }
    }

    private suspend fun createSession(
        seed: DeviceTransferSeed,
        requestId: DeviceTransferRequestId,
        role: DeviceTransferRole,
        parentScope: CoroutineScope,
    ): DeviceTransferSession {
        val scope = parentScope.childScope(supervised = true)
        val sessionCreator = sessionCreatorFactory.create(
            account = accountRepository.getWalletAccount(),
            activityReporting = StatementStoreActivityReporting.NotReported,
        )

        val communicationSession = sessionCreator.createSharedSecretSession(
            scope = scope,
            localAccountId = seed.ownLabel(role),
            remoteAccountId = seed.peerLabel(role),
            sharedSecret = seed.sessionSecret(requestId),
            maxStatementSize = DeviceTransferConstants.MAX_STATEMENT_SIZE,
            statementLifetime = StatementLifetime.Limited(DeviceTransferConstants.STATEMENT_LIFETIME),
        )
        val transport = DeviceTransferSessionTransport(communicationSession, scope)
        val peerFound = CompletableDeferred<Unit>()
        val signaling = SyncPeerChannelSignaling(transport = transport, scope = scope, onOfferIdDetermined = { peerFound.complete(Unit) })

        return DeviceTransferSession(
            requestId = requestId,
            role = role,
            signaling = signaling,
            sessionTransport = transport,
            peerChannelFactory = peerChannelFactory,
            timeProvider = timeProvider,
            scope = scope,
            peerFound = peerFound,
        )
    }

    private fun DeviceTransferSeed.ownLabel(role: DeviceTransferRole): AccountId = when (role) {
        DeviceTransferRole.SENDER -> senderLabel
        DeviceTransferRole.RECEIVER -> receiverLabel
    }

    private fun DeviceTransferSeed.peerLabel(role: DeviceTransferRole): AccountId = when (role) {
        DeviceTransferRole.SENDER -> receiverLabel
        DeviceTransferRole.RECEIVER -> senderLabel
    }
}
