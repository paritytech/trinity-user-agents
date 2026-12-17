package io.paritytech.polkadotapp.feature_products_impl.data.storage

import com.google.gson.Gson
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.data.storage.preferences.Preferences
import io.paritytech.polkadotapp.feature_chats_api.domain.LegacyProductRoomFooter
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.truapi.ChatRoomFooter
import uniffi.truapi.ProductId

class ProductRoomFooterStorageTest {
    private val product = ProductId.parse("dim2.dot").getOrThrow()

    private fun storageWith(raw: String?) = RealProductRoomFooterStorage(
        mockk<Preferences> { every { getString(any<String>()) } returns raw },
        Gson(),
    )

    @Test
    fun `a stored card footer decodes for the import`() {
        val raw = """[{"roomId":"jollity","kind":"Card","messageType":"register","payloadHex":"0102ff"}]"""

        val footer = storageWith(raw).readForImport(product, "jollity")

        assertTrue(footer is LegacyProductRoomFooter.Stored)
        val card = (footer as LegacyProductRoomFooter.Stored).footer as ChatRoomFooter.Card
        assertEquals("register", card.v1.messageType)
        assertTrue(card.v1.payload.contentEquals(byteArrayOf(1, 2, -1)))
    }

    @Test
    fun `a valid list with other rooms reports the room as missing`() {
        val raw = """[{"roomId":"other","kind":"Empty"}]"""

        assertEquals(
            LegacyProductRoomFooter.Missing,
            storageWith(raw).readForImport(product, "jollity"),
        )
    }

    @Test
    fun `a broken footer only blocks its own room when the room id is known`() {
        val storage = storageWith(
            """[
                {"roomId":"broken","kind":"Card","messageType":"register"},
                {"roomId":"healthy","kind":"Empty"},
                {"roomId":"invalid","kind":"Card","payloadHex":{}}
            ]"""
        )

        assertEquals(LegacyProductRoomFooter.Stored(ChatRoomFooter.Empty), storage.readForImport(product, "healthy"))
        assertEquals(LegacyProductRoomFooter.Missing, storage.readForImport(product, "absent"))
        assertEquals(LegacyProductRoomFooter.Malformed, storage.readForImport(product, "broken"))
        assertEquals(LegacyProductRoomFooter.Malformed, storage.readForImport(product, "invalid"))
    }

    @Test
    fun `an absent preference and an empty valid list report the room as missing`() {
        assertEquals(LegacyProductRoomFooter.Missing, storageWith(null).readForImport(product, "jollity"))
        assertEquals(LegacyProductRoomFooter.Missing, storageWith("[]").readForImport(product, "jollity"))
    }

    @Test
    fun `a blank value or JSON null is malformed instead of a missing footer`() {
        assertEquals(LegacyProductRoomFooter.Malformed, storageWith("").readForImport(product, "jollity"))
        assertEquals(LegacyProductRoomFooter.Malformed, storageWith("   ").readForImport(product, "jollity"))
        assertEquals(LegacyProductRoomFooter.Malformed, storageWith("null").readForImport(product, "jollity"))
    }

    @Test
    fun `malformed json is reported instead of becoming a text input`() {
        assertEquals(LegacyProductRoomFooter.Malformed, storageWith("{not-json").readForImport(product, "jollity"))
        assertEquals(LegacyProductRoomFooter.Malformed, storageWith("[null]").readForImport(product, "jollity"))
    }

    @Test
    fun `card entries with missing or invalid fields are malformed`() {
        val cases = listOf(
            """[{"kind":"Empty"}]""",
            """[{"roomId":"","kind":"Empty"}]""",
            """[{"roomId":"jollity"}]""",
            """[{"roomId":"jollity","kind":"Unknown"}]""",
            """[{"roomId":"jollity","kind":"Card","payloadHex":"01"}]""",
            """[{"roomId":"jollity","kind":"Card","messageType":"","payloadHex":"01"}]""",
            """[{"roomId":"jollity","kind":"Card","messageType":"   ","payloadHex":"01"}]""",
            """[{"roomId":"jollity","kind":"Card","messageType":42,"payloadHex":"01"}]""",
            """[{"roomId":"jollity","kind":"Card","messageType":"register"}]""",
            """[{"roomId":"jollity","kind":"Card","messageType":"register","payloadHex":"zz"}]""",
        )

        cases.forEach { raw ->
            assertEquals(raw, LegacyProductRoomFooter.Malformed, storageWith(raw).readForImport(product, "jollity"))
        }
    }
}
