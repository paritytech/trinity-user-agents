package io.paritytech.polkadotapp.feature_chats_impl.presentation.util

import org.junit.Assert.assertEquals
import org.junit.Test

class SearchPullGesturesTest {
    @Test
    fun `bar follows the finger 1 to 1 up to a full pull`() {
        assertEquals(150f, SearchPullGestures.offset(150f, FULL), EPS)
        assertEquals(FULL, SearchPullGestures.offset(FULL, FULL), EPS)
    }

    @Test
    fun `bar follows half the finger travel past a full pull`() {
        assertEquals(250f, SearchPullGestures.offset(300f, FULL), EPS)
    }

    @Test
    fun `bar keeps moving however far the finger pulls`() {
        assertEquals(1100f, SearchPullGestures.offset(2000f, FULL), EPS)
    }

    @Test
    fun `pull is the inverse of offset on both sides of a full pull`() {
        listOf(0f, 120f, FULL, 260f, 900f).forEach { pull ->
            assertEquals(pull, SearchPullGestures.pull(SearchPullGestures.offset(pull, FULL), FULL), EPS)
        }
    }

    @Test
    fun `bar moves at finger speed before a full pull`() {
        assertEquals(1200f, SearchPullGestures.barVelocity(1200f, 150f, FULL), EPS)
    }

    @Test
    fun `bar moves at half the finger speed past a full pull`() {
        assertEquals(600f, SearchPullGestures.barVelocity(1200f, 250f, FULL), EPS)
    }

    private companion object {
        const val FULL = 200f
        const val EPS = 0.001f
    }
}
