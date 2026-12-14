package io.paritytech.polkadotapp.feature_dotns_impl.domain.dotNs

import io.paritytech.polkadotapp.feature_dotns_impl.data.storage.ContentHash

data class DotNsNameVersion(val contentHash: ContentHash?, val records: Map<String, String?>) {
    fun with(change: DotNsNameChange): DotNsNameVersion {
        return DotNsNameVersion(contentHash = change.contentHash ?: contentHash, records = records + change.records)
    }
}
