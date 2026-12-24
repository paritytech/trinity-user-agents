package io.paritytech.polkadotapp.feature_chats_impl.domain.models

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ShareSessionIdTest {
    @Test
    fun `id is well formed when it was generated`() {
        assertTrue(ShareSessionId.new().isWellFormed)
    }

    @Test
    fun `id is not well formed when it walks out of the share directory`() {
        assertFalse(ShareSessionId("../../..").isWellFormed)
        assertFalse(ShareSessionId("..").isWellFormed)
        assertFalse(ShareSessionId("00000000-0000-0000-0000-000000000000/../..").isWellFormed)
    }

    @Test
    fun `id is not well formed when it is empty`() {
        assertFalse(ShareSessionId("").isWellFormed)
    }
}
