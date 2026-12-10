package io.paritytech.polkadotapp.feature_statement_store_impl.data.encryption

import io.paritytech.polkadotapp.common.data.encryption.MessageEncryption
import io.paritytech.polkadotapp.common.data.encryption.chaCha20Poly1305
import io.paritytech.polkadotapp.common.data.encryption.hkdfSha256
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.SessionSharedSecret

fun SessionSharedSecret.toMessageEncryption(): MessageEncryption {
    return MessageEncryption.chaCha20Poly1305(hkdfSha256(bytes.value))
}
