package io.paritytech.polkadotapp.tools_media_connection_impl.nativeMedia

import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.os.Bundle
import io.mockk.every
import io.mockk.mockk
import io.mockk.mockkConstructor
import io.mockk.spyk
import io.mockk.unmockkAll
import io.mockk.verify
import kotlinx.coroutines.CompletableDeferred
import org.junit.After
import org.junit.Assert.assertFalse
import org.junit.Before
import org.junit.Test

class NativeMediaConsentActivityTest {
    private val dialog = mockk<AlertDialog>(relaxed = true)
    private val request = NativeMediaPrompts.Request("Microphone", "Allow?", null, CompletableDeferred())

    @Before
    fun setUp() {
        NativeMediaPrompts.requests[REQUEST] = request
        mockkConstructor(AlertDialog.Builder::class)
        every { anyConstructed<AlertDialog.Builder>().setTitle(any<CharSequence>()) } answers { self as AlertDialog.Builder }
        every { anyConstructed<AlertDialog.Builder>().setMessage(any<CharSequence>()) } answers { self as AlertDialog.Builder }
        every { anyConstructed<AlertDialog.Builder>().setPositiveButton(any<Int>(), any()) } answers { self as AlertDialog.Builder }
        every { anyConstructed<AlertDialog.Builder>().setNegativeButton(any<Int>(), any()) } answers { self as AlertDialog.Builder }
        every { anyConstructed<AlertDialog.Builder>().setOnCancelListener(any()) } answers { self as AlertDialog.Builder }
        every { anyConstructed<AlertDialog.Builder>().show() } returns dialog
    }

    @After
    fun tearDown() {
        NativeMediaPrompts.requests.clear()
        unmockkAll()
    }

    // Android leaks the window of a dialog that outlives its activity.
    @Test
    fun `turning the phone takes the dialog down and leaves the question open`() {
        val activity = spyk(NativeMediaConsentActivity()) {
            every { intent } returns mockk<Intent> { every { getStringExtra("request") } returns REQUEST }
            every { isChangingConfigurations } returns true
        }
        activity.lifecycle("onCreate", Bundle::class.java to null)

        activity.lifecycle("onDestroy")

        verify(exactly = 1) { dialog.dismiss() }
        assertFalse(request.result.isCompleted)
    }

    private fun Activity.lifecycle(name: String, vararg arguments: Pair<Class<*>, Any?>) {
        NativeMediaConsentActivity::class.java
            .getDeclaredMethod(name, *arguments.map { it.first }.toTypedArray())
            .apply { isAccessible = true }
            .invoke(this, *arguments.map { it.second }.toTypedArray())
    }

    private companion object {
        const val REQUEST = "request"
    }
}
