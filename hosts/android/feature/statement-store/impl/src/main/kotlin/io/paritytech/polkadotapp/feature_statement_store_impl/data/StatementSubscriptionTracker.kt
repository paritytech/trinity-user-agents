package io.paritytech.polkadotapp.feature_statement_store_impl.data

import kotlinx.coroutines.flow.Flow

interface StatementSubscriptionTracker {
    fun <T> track(pages: Flow<Result<T>>): Flow<Result<T>>
}

object UntrackedStatementSubscriptions : StatementSubscriptionTracker {
    override fun <T> track(pages: Flow<Result<T>>): Flow<Result<T>> = pages
}
