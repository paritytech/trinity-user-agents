package io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer

import io.novasama.substrate_sdk_android.extensions.fromHex
import io.paritytech.polkadotapp.test_shared.assertHexEquals
import org.junit.Test
import java.util.UUID

class DeviceTransferSeedTest {
    private val seed = DeviceTransferSeed.fromEntropy(ENTROPY.fromHex())

    @Test
    fun `derives the sender and receiver labels from the entropy`() {
        assertHexEquals(SENDER_LABEL.fromHex(), seed.senderLabel.value)
        assertHexEquals(RECEIVER_LABEL.fromHex(), seed.receiverLabel.value)
    }

    @Test
    fun `derives the request topic and the request encryption key from the entropy`() {
        assertHexEquals(REQUEST_TOPIC.fromHex(), seed.requestTopic.value)
        assertHexEquals(REQUEST_ENCRYPTION_KEY.fromHex(), seed.requestKey.bytes.value)
    }

    @Test
    fun `derives the active installation topic and encryption key from the entropy`() {
        assertHexEquals(ACTIVE_DEVICE_TOPIC.fromHex(), seed.activeDeviceTopic.value)
        assertHexEquals(ACTIVE_DEVICE_ENCRYPTION_KEY.fromHex(), seed.activeDeviceKey.bytes.value)
    }

    @Test
    fun `derives the session secret from the entropy and the request id`() {
        val sessionSecret = seed.sessionSecret(UUID.fromString(REQUEST_ID))

        assertHexEquals(SESSION_SECRET.fromHex(), sessionSecret.bytes.value)
    }

    private companion object {
        const val ENTROPY = "000102030405060708090a0b0c0d0e0f"
        const val REQUEST_ID = "1b4e28ba-2fa1-41d2-883f-0016d3cca427"

        const val SENDER_LABEL = "c698eeb293f2520a130d9ec22c68ae5359ec1b92df0523fba4bbae0471129746"
        const val RECEIVER_LABEL = "78e71f96a97df2279bb3ee3938fb329c71010bea54f34d265c5f5e97bf629b4f"
        const val REQUEST_TOPIC = "259721d79610866b25e13e8fbd8510fee77afa17ee7c550ca37b8c8beb6c25db"
        const val REQUEST_ENCRYPTION_KEY = "f73b05500e0371fb3069f51e16c48e422d956bb04834bd2e662b3c3cace4e7b6"
        const val SESSION_SECRET = "97f80e6ebc702c555462c985ba76d9e07d3f9b827039cc0a5aa5fdd328741045"
        const val ACTIVE_DEVICE_TOPIC = "083ddfa0ed96eeb898535425fd7525843fead54f834d03de5daba6cda72aad7c"
        const val ACTIVE_DEVICE_ENCRYPTION_KEY = "ee4d7dd27e69ad9b39c995bafb07c24e73239e918d1bfe37dc940e2a818b162b"
    }
}
