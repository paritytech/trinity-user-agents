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
    fun `nftPurses encodes to the frozen vector`() {
        val purse = NftPurseScale(
            id = 3u,
            name = "Tickets",
            ownerTag = byteArrayOf(0x01, 0x02),
            highestIndices = listOf(NftHighestItemIndexScale(installationId = ByteArray(32) { 0x22 }, index = 7u)),
        )
        val withoutItems = NftPurseScale(id = UInt.MAX_VALUE, name = "Main", ownerTag = byteArrayOf(), highestIndices = emptyList())
        val entity: SyncEntityScale = SyncEntityScale.NftPurses(purses = listOf(purse, withoutItems))

        val expected = "0d" + "08" +
            "03000000" + "1c5469636b657473" + "080102" + "04" + "22".repeat(32) + "07000000" +
            "ffffffff" + "104d61696e" + "00" + "00"

        assertEquals(expected, BinaryScale.encodeToByteArray(entity).toHexString())
    }

    @Test
    fun `nftHandoffs encodes to the frozen vector`() {
        val entity: SyncEntityScale = SyncEntityScale.NftHandoffs(
            handoffs = listOf(handoff(revision = NftRevisionScale(instance = 5uL, stateNonce = 6uL)), handoff(revision = null)),
        )

        val handoffHex = "03000000" + "22".repeat(32) + "07000000" + "04aa"
        val expected = "0e" + "08" + handoffHex + "01" + "0500000000000000" + "0600000000000000" + handoffHex + "00"

        assertEquals(expected, BinaryScale.encodeToByteArray(entity).toHexString())
    }

    @Test
    fun `nftCheques encodes to the frozen vector`() {
        val cheque = NftChequeScale(
            creator = "a.dot",
            purseId = 3u,
            createdAt = 1_700_000_000_000uL,
            destination = byteArrayOf(0x01),
            cheque = byteArrayOf(0x02, 0x03),
        )
        val entity: SyncEntityScale = SyncEntityScale.NftCheques(cheques = listOf(cheque))

        val expected = "0f" + "04" + "14612e646f74" + "03000000" + "0068e5cf8b010000" + "0401" + "080203"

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

    private fun handoff(revision: NftRevisionScale?) = NftHandoffScale(
        purseId = 3u,
        installationId = ByteArray(32) { 0x22 },
        itemIndex = 7u,
        handoffTag = byteArrayOf(0xaa.toByte()),
        revision = revision,
    )

    private fun statusUpdate(messageId: String, status: CoinageMessageStatusScale) = CoinageMessageStatusUpdateScale(
        chatId = ChatIdScale.Contact(accountId),
        messageId = messageId,
        status = status,
    )
}
