package io.paritytech.polkadotapp.feature_statement_store_api.domain.models

import io.paritytech.polkadotapp.common.domain.model.DataByteArray
import io.paritytech.polkadotapp.common.domain.model.X25519SharedSecret
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray

@JvmInline
value class SessionSharedSecret private constructor(val bytes: DataByteArray) {
    companion object {
        const val SIZE_BYTES = 32

        fun fromX25519(sharedSecret: X25519SharedSecret): SessionSharedSecret = SessionSharedSecret(sharedSecret.bytes)

        fun fromDerivedBytes(bytes: ByteArray): SessionSharedSecret {
            require(bytes.size == SIZE_BYTES) { "Derived SessionSharedSecret must be $SIZE_BYTES bytes, got ${bytes.size}" }

            return SessionSharedSecret(bytes.toDataByteArray())
        }
    }
}
