package io.paritytech.polkadotapp.feature_dotns_gateway_api.domain.model

import io.paritytech.polkadotapp.common.domain.model.AccountEcdhKey

class DotNsAccountNames(
    val liteLabel: String?,
    val fullLabel: String?,
    val liteChatKey: AccountEcdhKey?,
)
