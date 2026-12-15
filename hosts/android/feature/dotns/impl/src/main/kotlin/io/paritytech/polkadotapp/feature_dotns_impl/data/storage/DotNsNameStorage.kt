package io.paritytech.polkadotapp.feature_dotns_impl.data.storage

import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsName
import io.paritytech.polkadotapp.feature_dotns_impl.domain.dotNs.StoredDotNsName
import kotlinx.coroutines.flow.Flow

interface DotNsNameStorage {
    fun get(dotNsName: DotNsName): StoredDotNsName?

    fun putAll(names: Map<DotNsName, StoredDotNsName>)

    fun all(): Map<DotNsName, StoredDotNsName>

    fun observeAll(): Flow<Map<DotNsName, StoredDotNsName>>

    fun clear()
}
