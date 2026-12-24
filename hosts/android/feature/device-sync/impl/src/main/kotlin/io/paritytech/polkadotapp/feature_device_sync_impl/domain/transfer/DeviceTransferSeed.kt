package io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer

import io.paritytech.polkadotapp.common.data.encryption.hkdfSha256
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.domain.model.AeadKey
import io.paritytech.polkadotapp.common.domain.model.DataByteArray
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.common.utils.blake2b256
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferRequestId
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.SessionSharedSecret

class DeviceTransferSeed private constructor(entropy: ByteArray) {
    companion object {
        private const val TRANSFER_SEED_LABEL = "deviceTransfer"
        private const val SENDER_LABEL = "sender"
        private const val RECEIVER_LABEL = "receiver"
        private const val REQUEST_TOPIC_LABEL = "requestTopic"
        private const val REQUEST_KEY_LABEL = "requestKey"
        private const val SESSION_KEY_LABEL = "deviceTransferSession"
        private const val ACTIVE_DEVICE_TOPIC_LABEL = "activeDeviceTopic"
        private const val ACTIVE_DEVICE_KEY_LABEL = "activeDeviceEncryptionKey"

        fun fromEntropy(entropy: ByteArray): DeviceTransferSeed = DeviceTransferSeed(entropy)

        private fun khash(key: ByteArray, data: String): ByteArray {
            return data.encodeToByteArray().blake2b256(key = key)
        }
    }

    private val transferSeed: ByteArray = khash(entropy, TRANSFER_SEED_LABEL)

    val senderLabel: AccountId = khash(transferSeed, SENDER_LABEL).toDataByteArray()
    val receiverLabel: AccountId = khash(transferSeed, RECEIVER_LABEL).toDataByteArray()

    val requestTopic: DataByteArray = khash(transferSeed, REQUEST_TOPIC_LABEL).toDataByteArray()
    val requestKey: AeadKey = hkdfSha256(khash(transferSeed, REQUEST_KEY_LABEL))

    val activeDeviceTopic: DataByteArray = khash(entropy, ACTIVE_DEVICE_TOPIC_LABEL).toDataByteArray()
    val activeDeviceKey: AeadKey = hkdfSha256(khash(entropy, ACTIVE_DEVICE_KEY_LABEL))

    fun sessionSecret(requestId: DeviceTransferRequestId): SessionSharedSecret {
        return SessionSharedSecret.fromDerivedBytes(khash(transferSeed, SESSION_KEY_LABEL + requestId))
    }
}
