package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.parity.truapi.StackHostBridge
import io.paritytech.polkadotapp.chains.multiNetwork.chain.ChainSyncService
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.feature_products_impl.presentation.stackNotice.StackNotices
import timber.log.Timber
import uniffi.truapi.StackStatus
import javax.inject.Inject

/**
 * Passes each status of the stack the core runs to the stack banner. Tells the chain sync when the stack's chain config
 * changes.
 */
class AppStackHostBridge @Inject constructor(
    private val notices: StackNotices,
    private val chainSync: ChainSyncService,
) : StackHostBridge {
    override fun stackChanged(status: StackStatus) {
        runCatching { notices.update(status) }.logFailure("truapi: the stack banner could not take the stack's status")
    }

    override fun chainConfigChanged() {
        Timber.i("truapi: the stack's chain config changed")
        chainSync.requestSync()
    }
}
