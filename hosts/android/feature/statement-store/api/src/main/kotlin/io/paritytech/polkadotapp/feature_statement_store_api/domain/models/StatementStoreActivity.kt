package io.paritytech.polkadotapp.feature_statement_store_api.domain.models

enum class StatementStoreActivity(val precedence: Int) {
    Idle(0),
    Waiting(1),
    Failed(2),
    Answered(3),
}
