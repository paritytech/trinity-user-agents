package io.paritytech.polkadotapp.feature_coinage_impl.data.mappers

import io.paritytech.polkadotapp.database.dao.CommittedCoinHandoffLocal
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.HandedOffCoin
import io.paritytech.polkadotapp.feature_coinage_impl.data.installation.toCoinageKeyIndex

fun CommittedCoinHandoffLocal.toDomain() = HandedOffCoin(
    index = installationId.toCoinageKeyIndex(derivationIndex),
    exponent = valueExponent,
)
