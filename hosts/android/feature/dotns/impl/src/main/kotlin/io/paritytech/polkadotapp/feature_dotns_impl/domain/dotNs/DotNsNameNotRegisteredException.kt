package io.paritytech.polkadotapp.feature_dotns_impl.domain.dotNs

import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsName

internal class DotNsNameNotRegisteredException(dotNsName: DotNsName) : IllegalStateException("Domain $dotNsName is not registered or has no content")
