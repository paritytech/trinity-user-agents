package io.paritytech.polkadotapp.feature_dotns_impl.data.storage

import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsName
import io.paritytech.polkadotapp.feature_dotns_impl.domain.dotNs.StoredDotNsName

interface DotNsNameStorage {
    fun get(dotNsName: DotNsName): StoredDotNsName?

    fun putAll(names: Map<DotNsName, StoredDotNsName>)

    fun all(): Map<DotNsName, StoredDotNsName>

    fun clear()
}
