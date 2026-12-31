package io.paritytech.polkadotapp.feature_device_sync_impl.domain.session

import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.utils.Identifiable
import io.paritytech.polkadotapp.feature_sso_api.domain.accountId
import io.paritytech.polkadotapp.feature_sso_api.domain.deviceId
import io.paritytech.polkadotapp.feature_statement_store_api.domain.CommunicationSession
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.cancel
import uniffi.truapi.PairedHost

/** Inter-own-device transport for one paired device. [dispose] cancels everything. */
class OwnDeviceSession(
    val host: PairedHost,
    val ourStatementAccountId: AccountId,
    val communicationSession: CommunicationSession,
    private val scope: CoroutineScope,
) : Identifiable {
    val statementAccountId: AccountId = host.peer.accountId

    override val identifier: String = host.deviceId

    fun dispose() {
        scope.cancel()
    }
}
