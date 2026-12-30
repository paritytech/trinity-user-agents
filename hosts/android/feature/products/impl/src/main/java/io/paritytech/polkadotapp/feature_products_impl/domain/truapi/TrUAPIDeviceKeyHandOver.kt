package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.novasama.substrate_sdk_android.extensions.fromHex
import io.paritytech.polkadotapp.common.data.storage.preferences.encrypted.EncryptedPreferences
import io.paritytech.polkadotapp.common.domain.model.X25519PrivateKey
import javax.inject.Inject

// Where the app kept its device key before the core held one; contacts still address it.
private const val APP_DEVICE_PRIVATE_KEY = "our_device_private_key"

class TrUAPIDeviceKeyHandOver @Inject constructor(
    private val encryptedPreferences: EncryptedPreferences,
) {
    fun keyToHandOver(): ByteArray? {
        if (!encryptedPreferences.hasKey(APP_DEVICE_PRIVATE_KEY) || encryptedPreferences.hasKey(deviceKeyPreference)) return null

        val stored = checkNotNull(encryptedPreferences.getDecryptedString(APP_DEVICE_PRIVATE_KEY)) { "Failed to read the device key" }
        val key = stored.fromHex()
        check(key.size == X25519PrivateKey.SIZE_BYTES) { "Invalid device key length" }
        return key
    }

    fun forgetHandedOverKey() {
        encryptedPreferences.removeKey(APP_DEVICE_PRIVATE_KEY)
    }
}
