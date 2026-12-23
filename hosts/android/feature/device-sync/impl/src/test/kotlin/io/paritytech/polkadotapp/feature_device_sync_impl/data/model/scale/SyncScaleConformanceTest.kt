package io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale

import io.novasama.substrate_sdk_android.extensions.toHexString
import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.BinaryScale
import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.encodeToByteArray
import org.junit.Assert.assertEquals
import org.junit.Test
import java.math.BigInteger

class SyncScaleConformanceTest {
    private val accountId = ByteArray(32) { 0x11 }
    private val chatIdHex = "00" + "11".repeat(32)

    @Test
    fun `coinsHandedOff encodes to the frozen vector`() {
        val entity: SyncEntityScale = SyncEntityScale.CoinsHandedOff(
            coins = listOf(
                HandedOffCoinScale(installationId = ByteArray(32) { 0x22 }, derivationIndex = 5uL, exponent = (-3).toShort()),
            ),
        )

        val expected = "09" + "04" + "22".repeat(32) + "0500000000000000" + "fdff"

        assertEquals(expected, BinaryScale.encodeToByteArray(entity).toHexString())
    }

    @Test
    fun `coinageMessagesStatusUpdated encodes every status to the frozen vector`() {
        val entity: SyncEntityScale = SyncEntityScale.CoinageMessagesStatusUpdated(
            updates = listOf(
                statusUpdate("a", CoinageMessageStatusScale.None),
                statusUpdate("b", CoinageMessageStatusScale.Claimed(partial = null)),
                statusUpdate("c", CoinageMessageStatusScale.Claimed(partial = BigInteger.valueOf(100))),
                statusUpdate("d", CoinageMessageStatusScale.Failed),
                statusUpdate("e", CoinageMessageStatusScale.Reclaimed(amount = BigInteger.valueOf(1_000_000))),
            ),
        )

        val expected = "0a" + "14" +
            chatIdHex + "0461" + "00" +
            chatIdHex + "0462" + "01" + "00" +
            chatIdHex + "0463" + "01" + "01" + "9101" +
            chatIdHex + "0464" + "02" +
            chatIdHex + "0465" + "03" + "02093d00"

        assertEquals(expected, BinaryScale.encodeToByteArray(entity).toHexString())
    }

    @Test
    fun `chatsSeenStateUpdated encodes to the frozen vector`() {
        val entity: SyncEntityScale = SyncEntityScale.ChatsSeenStateUpdated(
            states = listOf(
                ChatSeenStateScale(
                    chatId = ChatIdScale.Contact(accountId),
                    peerSeen = SeenMarkScale(messageId = "p", timestamp = 1_700_000_000_000uL),
                    sentSeen = null,
                ),
                ChatSeenStateScale(
                    chatId = ChatIdScale.Contact(accountId),
                    peerSeen = null,
                    sentSeen = SeenMarkScale(messageId = "s", timestamp = 42uL),
                ),
            ),
        )

        val expected = "0c" + "08" +
            chatIdHex + "01" + "0470" + "0068e5cf8b010000" + "00" +
            chatIdHex + "00" + "01" + "0473" + "2a00000000000000"

        assertEquals(expected, BinaryScale.encodeToByteArray(entity).toHexString())
    }

    @Test
    fun `file header with its hash encodes to the frozen vector`() {
        val message: SyncFileMessageScale = SyncFileMessageScale.Header(
            FileHeaderScale(requestId = 7u, fileIndex = 2u, totalSize = 1_048_576uL, fileHash = ByteArray(32) { 0xab.toByte() }),
        )

        val expected = "01" + "07000000" + "02000000" + "0000100000000000" + "ab".repeat(32)

        assertEquals(expected, BinaryScale.encodeToByteArray(message).toHexString())
    }

    private fun statusUpdate(messageId: String, status: CoinageMessageStatusScale) = CoinageMessageStatusUpdateScale(
        chatId = ChatIdScale.Contact(accountId),
        messageId = messageId,
        status = status,
    )
}
