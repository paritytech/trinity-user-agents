package io.paritytech.polkadotapp.feature_dotns_impl.data.model

import io.paritytech.polkadotapp.feature_dotns_impl.data.storage.ContentHash
import kotlinx.serialization.Serializable

@Serializable
class StoredDotNsNameLocal(val served: DotNsNameVersionLocal, val update: DotNsNameChangeLocal?)

@Serializable
class DotNsNameVersionLocal(val contentHash: ContentHash?, val records: Map<String, String?>)

@Serializable
class DotNsNameChangeLocal(val contentHash: ContentHash?, val records: Map<String, String?>)
