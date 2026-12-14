package io.paritytech.polkadotapp.feature_statement_store_api.domain

import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.ChainId
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.StatementStoreActivity
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.StatementStoreActivityReporting
import kotlinx.coroutines.flow.Flow

interface StatementStorePeer {
    /** The chain whose socket carries statement-store traffic; the store opens none of its own. */
    val chainId: ChainId

    /**
     * The highest-precedence reading across the incoming subscriptions of sessions created with
     * [StatementStoreActivityReporting.Reported], Idle when none is open. A failed one counts until the next
     * subscription opens. A subscription the peer stopped serving looks exactly like a quiet one, since the
     * socket silently re-sends subscribe requests on reconnect.
     */
    fun observeActivity(): Flow<StatementStoreActivity>
}
