package io.paritytech.polkadotapp.feature_dotns_api.domain

interface DotNsUpdates {
    suspend fun fetchUpdates(dotNsNames: Collection<DotNsName>): Result<Unit>

    fun namesOnDevice(): Set<DotNsName>
}
