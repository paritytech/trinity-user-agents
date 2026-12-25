package io.paritytech.polkadotapp.common.data.storage.preferences.encrypted

import io.paritytech.polkadotapp.common.data.storage.preferences.Preferences
import io.paritytech.polkadotapp.common.utils.flowOfAll
import kotlinx.coroutines.flow.map
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
internal class RealEncryptedPreferences @Inject constructor(
    private val preferences: Preferences,
    private val encryptionUtil: EncryptionUtil
) : EncryptedPreferences {
    override val storageIdentifier: String get() = preferences.storageIdentifier

    override fun putEncryptedStringCommitted(field: String, value: String) {
        val encrypted = encryptionUtil.encrypt(value)
        check(encrypted.isNotEmpty()) { "Preference encryption failed" }
        check(preferences.putStringNow(field, encrypted)) { "Preferences commit failed" }
    }

    override fun removeKeyCommitted(field: String) {
        check(preferences.removeStringNow(field)) { "Preferences commit failed" }
    }

    override fun putEncryptedString(
        field: String,
        value: String,
    ) {
        preferences.putString(field, encryptionUtil.encrypt(value))
    }

    override fun putEncryptedStringNow(
        field: String,
        value: String?,
    ): Boolean {
        val encrypted = value?.let { encryptionUtil.encrypt(it) }
        if (encrypted == "") return false

        val previous = preferences.getString(field)
        if (preferences.putStringNow(field, encrypted)) return true

        // SharedPreferences changes its in-memory copy even when the disk commit fails.
        preferences.putString(field, previous)
        return false
    }

    override fun getDecryptedString(field: String): String? {
        val encryptedString = preferences.getString(field)
        return encryptedString?.let { encryptionUtil.decrypt(it) }
    }

    override fun hasKey(field: String): Boolean {
        return preferences.contains(field)
    }

    override fun keysStartingWith(prefix: String): List<String> = preferences.fieldsStartingWith(prefix)

    override fun removeKey(field: String) {
        preferences.removeField(field)
    }

    override fun decryptedStringFlow(field: String) = flowOfAll {
        preferences.stringFlow(field)
            .map { encryptedString ->
                encryptedString?.let { encryptionUtil.decrypt(it) }
            }
    }
}
