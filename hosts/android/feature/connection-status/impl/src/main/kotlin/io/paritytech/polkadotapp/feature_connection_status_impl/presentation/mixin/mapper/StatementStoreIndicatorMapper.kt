package io.paritytech.polkadotapp.feature_connection_status_impl.presentation.mixin.mapper

import io.paritytech.polkadotapp.feature_connection_status_api.domain.model.ChainConnectionPresentation
import io.paritytech.polkadotapp.feature_connection_status_api.domain.model.ChainHealth
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.mixin.ChainHealthIndicator
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.StatementStoreActivity

internal fun ChainHealth?.statementStoreIndicator(activity: StatementStoreActivity): ChainHealthIndicator =
    when (this?.connection) {
        null, ChainConnectionPresentation.Connecting -> ChainHealthIndicator.Connecting
        ChainConnectionPresentation.Disconnected -> ChainHealthIndicator.Disconnected
        ChainConnectionPresentation.Offline -> ChainHealthIndicator.Offline
        ChainConnectionPresentation.Connected -> when (activity) {
            StatementStoreActivity.Idle, StatementStoreActivity.Answered -> ChainHealthIndicator.Healthy(liveness = null)
            StatementStoreActivity.Waiting -> ChainHealthIndicator.Connecting
            StatementStoreActivity.Failed -> ChainHealthIndicator.Unavailable
        }
    }
