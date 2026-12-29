package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.paritytech.polkadotapp.chains.multiNetwork.KnownChains
import io.paritytech.polkadotapp.chains.multiNetwork.connection.ChainConnectionRefCounter
import io.paritytech.polkadotapp.chains.multiNetwork.connection.withConnectionEnabled
import io.paritytech.polkadotapp.common.domain.model.intoAccountId
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.OnExistingAllocationStrategy
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.SlotPriority
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlotAllocationError
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlotAllocator
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlotHolder
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlotTag
import uniffi.truapi.PairedHostSlotException
import uniffi.truapi.PairedSsoPeer
import javax.inject.Inject

internal val PAIRED_HOST_SLOT_TAG = StatementStoreSlotTag("paired-host")

private const val SLOT_CONNECTION_TAG = "PairedHostSlot"

class TrUAPIPairedHostSlots @Inject constructor(
    private val slotAllocator: StatementStoreSlotAllocator,
    private val pendingPairing: PendingHostPairing,
    private val chainConnectionRefCounter: ChainConnectionRefCounter,
    private val knownChains: KnownChains,
) {
    suspend fun allocate(peer: PairedSsoPeer) {
        val holder = StatementStoreSlotHolder.Remote(peer.statementAccountId.intoAccountId())

        slotAllocator.allocatedTargets(PAIRED_HOST_SLOT_TAG)
            .flatMap { hostsOnRecord ->
                // The core asks again for a host that is already paired. IGNORE keeps the slot on record, renewed if
                // it is from an earlier period, where INCREASE would take one more. A host with none on record gets
                // INCREASE: IGNORE goes by the chain's table, which still lists a host unpaired this period, and
                // would record no slot to renew.
                val strategy = if (holder.accountId in hostsOnRecord) {
                    OnExistingAllocationStrategy.IGNORE
                } else {
                    OnExistingAllocationStrategy.INCREASE
                }

                // The core finishes an approved pairing after its sheet has closed, when no screen keeps the chain
                // connected.
                chainConnectionRefCounter.withConnectionEnabled(knownChains.people, SLOT_CONNECTION_TAG) {
                    with(pendingPairing.diagnostics) {
                        slotAllocator.allocate(holder, strategy, SlotPriority.High, PAIRED_HOST_SLOT_TAG)
                    }
                }
            }
            .logFailure("no statement slot for paired host ${holder.accountId}")
            .onFailure { throw it.toSlotException() }
    }

    suspend fun release(peer: PairedSsoPeer) {
        val accountId = peer.statementAccountId.intoAccountId()

        slotAllocator.deallocateAllSlots(accountId)
            .logFailure("statement slot of paired host $accountId was not released")
    }

    private fun Throwable.toSlotException(): PairedHostSlotException = when (this) {
        is StatementStoreSlotAllocationError.NoAllocationAvailable -> PairedHostSlotException.NoFreeSlot()
        else -> PairedHostSlotException.Failed(message ?: this::class.simpleName.orEmpty())
    }
}
