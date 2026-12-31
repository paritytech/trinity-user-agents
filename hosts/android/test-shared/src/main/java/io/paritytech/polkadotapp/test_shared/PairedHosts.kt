package io.paritytech.polkadotapp.test_shared

import uniffi.truapi.PairedHost
import uniffi.truapi.PairedSsoPeer
import uniffi.truapi.PairingProposalMetadata

fun pairedDesktop() = PairedHost(
    pairingId = 1L,
    peer = PairedSsoPeer(ByteArray(32) { 1 }, ByteArray(32) { 2 }),
    metadata = PairingProposalMetadata("Polkadot Desktop", null, null, null, null),
    pairedAt = 1_700_000_000uL,
)
