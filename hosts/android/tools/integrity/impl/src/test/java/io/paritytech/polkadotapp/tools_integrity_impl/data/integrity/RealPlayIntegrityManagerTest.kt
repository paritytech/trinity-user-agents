package io.paritytech.polkadotapp.tools_integrity_impl.data.integrity

import com.google.android.gms.tasks.OnFailureListener
import com.google.android.gms.tasks.OnSuccessListener
import com.google.android.gms.tasks.Task
import com.google.android.play.core.integrity.IntegrityManager
import com.google.android.play.core.integrity.IntegrityTokenResponse
import io.mockk.every
import io.mockk.mockk
import io.mockk.slot
import io.paritytech.polkadotapp.tools_integrity_api.domain.error.IntegrityError
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import kotlin.time.Duration.Companion.seconds

class RealPlayIntegrityManagerTest {
    private val integrityManager: IntegrityManager = mockk()
    private val manager = RealPlayIntegrityManager(integrityManager)

    @Test
    fun `a token request that never answers fails as transient`() = runTest(timeout = 5.seconds) {
        // The reported hang: Play services held the request for 5 minutes before failing
        every { integrityManager.requestIntegrityToken(any()) } returns pendingTask()

        val result = manager.generateIntegrityToken(NONCE)

        assertEquals(IntegrityError.AttestationTransient, result.exceptionOrNull())
    }

    @Test
    fun `a token request that answers in time returns the token`() = runTest {
        every { integrityManager.requestIntegrityToken(any()) } returns succeedingTask(TOKEN)

        val result = manager.generateIntegrityToken(NONCE)

        assertEquals(TOKEN, result.getOrNull())
    }

    private fun pendingTask(): Task<IntegrityTokenResponse> {
        val task = mockk<Task<IntegrityTokenResponse>>()
        every { task.addOnSuccessListener(any<OnSuccessListener<IntegrityTokenResponse>>()) } returns task
        every { task.addOnFailureListener(any<OnFailureListener>()) } returns task

        return task
    }

    private fun succeedingTask(token: String): Task<IntegrityTokenResponse> {
        val response = mockk<IntegrityTokenResponse> { every { token() } returns token }
        val task = mockk<Task<IntegrityTokenResponse>>()
        val listener = slot<OnSuccessListener<IntegrityTokenResponse>>()
        every { task.addOnSuccessListener(capture(listener)) } answers {
            listener.captured.onSuccess(response)
            task
        }
        every { task.addOnFailureListener(any<OnFailureListener>()) } returns task

        return task
    }

    private companion object {
        const val NONCE = "nonce"
        const val TOKEN = "token"
    }
}
