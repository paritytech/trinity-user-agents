package io.paritytech.polkadotapp.feature_dotns_impl.data.mappers

import io.paritytech.polkadotapp.feature_dotns_impl.data.model.DotNsNameVersionLocal
import io.paritytech.polkadotapp.feature_dotns_impl.data.model.StoredDotNsNameLocal
import io.paritytech.polkadotapp.feature_dotns_impl.domain.dotNs.DotNsNameVersion
import io.paritytech.polkadotapp.feature_dotns_impl.domain.dotNs.StoredDotNsName

fun StoredDotNsName.toLocal(): StoredDotNsNameLocal {
    return StoredDotNsNameLocal(served = served.toLocal())
}

fun StoredDotNsNameLocal.toDomain(): StoredDotNsName {
    return StoredDotNsName(served = served.toDomain())
}

private fun DotNsNameVersion.toLocal() = DotNsNameVersionLocal(contentHash = contentHash, records = records)

private fun DotNsNameVersionLocal.toDomain() = DotNsNameVersion(contentHash = contentHash, records = records)
