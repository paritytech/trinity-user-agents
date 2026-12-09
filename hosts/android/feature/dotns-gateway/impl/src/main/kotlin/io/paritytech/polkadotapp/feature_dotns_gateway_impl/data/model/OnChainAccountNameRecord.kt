package io.paritytech.polkadotapp.feature_dotns_gateway_impl.data.model

import androidx.annotation.Keep
import io.paritytech.polkadotapp.common.utils.scale.AccountEcdhKeyScale
import io.paritytech.polkadotapp.common.utils.scale.toDomain
import io.paritytech.polkadotapp.feature_dotns_gateway_api.domain.model.DotNsAccountNames
import kotlinx.serialization.Serializable

@Keep
@Serializable
class OnChainAccountNameRecord(
    val lite: OnChainNameEntry?,
    val full: OnChainNameEntry?,
)

@Keep
@Serializable
class OnChainNameEntry(
    val label: String,
    val chat: AccountEcdhKeyScale?,
)

fun OnChainAccountNameRecord.toDomain(): DotNsAccountNames {
    val liteChatKey = lite?.chat?.toDomain()?.getOrNull()

    return DotNsAccountNames(liteLabel = lite?.label, fullLabel = full?.label, liteChatKey = liteChatKey)
}
