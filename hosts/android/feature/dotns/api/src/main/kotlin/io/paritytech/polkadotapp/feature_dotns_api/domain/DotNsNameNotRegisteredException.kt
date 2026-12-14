package io.paritytech.polkadotapp.feature_dotns_api.domain

class DotNsNameNotRegisteredException(dotNsName: DotNsName) : IllegalStateException("Domain $dotNsName is not registered or has no content")
