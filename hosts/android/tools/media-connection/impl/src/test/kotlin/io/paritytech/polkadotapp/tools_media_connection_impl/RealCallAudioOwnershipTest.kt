package io.paritytech.polkadotapp.tools_media_connection_impl

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class RealCallAudioOwnershipTest {
    private val ownership = RealCallAudioOwnership()
    private val ended = mutableListOf<String>()

    @Test
    fun `a chat call ends every product call before it goes on`() {
        ownership.startProductCall("first") { ended += "first" }
        ownership.startProductCall("second") { ended += "second" }

        ownership.startChatCall()

        assertEquals(listOf("first", "second"), ended)
    }

    @Test
    fun `a product call is refused until the chat call is over`() {
        ownership.startChatCall()
        assertFalse(ownership.startProductCall("call") { ended += "call" })

        ownership.endChatCall()
        assertTrue(ownership.startProductCall("call") { ended += "call" })
    }

    // Ending a product call releases it while the chat call is still walking through the calls it ends.
    @Test
    fun `a product call releases itself while a chat call ends it`() {
        listOf("first", "second").forEach { call ->
            ownership.startProductCall(call) {
                ownership.endProductCall(call)
                ended += call
            }
        }

        ownership.startChatCall()

        assertEquals(listOf("first", "second"), ended)
    }

    @Test
    fun `a product call that is over is not ended again`() {
        ownership.startProductCall("call") { ended += "call" }
        ownership.endProductCall("call")

        ownership.startChatCall()

        assertEquals(emptyList<String>(), ended)
    }
}
