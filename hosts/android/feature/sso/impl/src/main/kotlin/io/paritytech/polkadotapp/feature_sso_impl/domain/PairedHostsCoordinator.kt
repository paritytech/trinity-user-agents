package io.paritytech.polkadotapp.feature_sso_impl.domain

import io.paritytech.polkadotapp.common.utils.flatten
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_chats_api.domain.devices.BroadcastDeviceLifecycleUseCase
import io.paritytech.polkadotapp.feature_sso_api.domain.PairedHosts
import io.paritytech.polkadotapp.feature_sso_api.domain.accountId
import io.paritytech.polkadotapp.feature_sso_api.domain.publicKey
import uniffi.truapi.PairedHostChange
import javax.inject.Inject

class PairedHostsCoordinator @Inject constructor(
    private val pairedHosts: PairedHosts,
    private val broadcastDeviceLifecycle: BroadcastDeviceLifecycleUseCase,
) {
    suspend fun run() = pairedHosts.serve().collect(::tellContacts)

    private suspend fun tellContacts(change: PairedHostChange) {
        runCancellableCatching {
            when (change) {
                is PairedHostChange.Added -> broadcastDeviceLifecycle.broadcastDeviceAdded(
                    statementAccountId = change.v1.peer.accountId,
                    encryptionPublicKey = change.v1.peer.publicKey,
                )
                is PairedHostChange.Removed -> broadcastDeviceLifecycle.broadcastDeviceRemoved(change.peer.accountId)
            }
        }.flatten().logFailure("Contacts were not told of a paired host change")
    }
}
