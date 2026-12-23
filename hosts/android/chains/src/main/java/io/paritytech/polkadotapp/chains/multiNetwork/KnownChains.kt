package io.paritytech.polkadotapp.chains.multiNetwork

import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.ChainId

/** The ids the app keeps the chains its features use under, as the build config of the Trinity stack gives them. */
class KnownChains(
    val people: ChainId,
    val assetHub: ChainId,
    val bulletIn: ChainId,
)
