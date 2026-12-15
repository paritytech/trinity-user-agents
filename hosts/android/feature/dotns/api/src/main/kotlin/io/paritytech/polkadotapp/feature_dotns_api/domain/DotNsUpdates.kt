package io.paritytech.polkadotapp.feature_dotns_api.domain

import kotlinx.coroutines.flow.Flow

interface DotNsUpdates {
    suspend fun fetchUpdates(dotNsNames: Collection<DotNsName>): Result<Set<DotNsName>>

    suspend fun applyUpdates(dotNsNames: Collection<DotNsName>): Set<DotNsName>

    fun observePendingUpdates(): Flow<Set<DotNsName>>

    fun namesOnDevice(): Set<DotNsName>
}
