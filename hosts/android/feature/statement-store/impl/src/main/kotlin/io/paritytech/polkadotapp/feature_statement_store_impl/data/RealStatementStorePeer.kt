package io.paritytech.polkadotapp.feature_statement_store_impl.data

import io.paritytech.polkadotapp.chains.multiNetwork.KnownChains
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.ChainId
import io.paritytech.polkadotapp.feature_statement_store_api.domain.StatementStorePeer
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.StatementStoreActivity
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.onCompletion
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.onStart
import kotlinx.coroutines.flow.update
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class RealStatementStorePeer @Inject constructor(
    knownChains: KnownChains,
) : StatementStorePeer, StatementSubscriptionTracker {
    override val chainId: ChainId = knownChains.people

    private val subscriptions = MutableStateFlow<Map<Any, StatementStoreActivity>>(emptyMap())

    override fun observeActivity(): Flow<StatementStoreActivity> = subscriptions
        .map { it.values.resolve() }
        .distinctUntilChanged()

    override fun <T> track(pages: Flow<Result<T>>): Flow<Result<T>> {
        val key = Any()

        return pages
            .onStart { opened(key) }
            .onEach { page -> if (page.isSuccess) answered(key) }
            .onCompletion { cause -> if (cause is CancellationException) closed(key) else failed(key) }
    }

    private fun opened(key: Any) = subscriptions.update { current ->
        current.filterValues { it != StatementStoreActivity.Failed } + (key to StatementStoreActivity.Waiting)
    }

    private fun answered(key: Any) = subscriptions.update { it + (key to StatementStoreActivity.Answered) }

    private fun failed(key: Any) = subscriptions.update { it + (key to StatementStoreActivity.Failed) }

    private fun closed(key: Any) = subscriptions.update { it - key }

    private fun Collection<StatementStoreActivity>.resolve(): StatementStoreActivity =
        maxByOrNull { it.precedence } ?: StatementStoreActivity.Idle
}
