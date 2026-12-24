package io.paritytech.polkadotapp.tools_push_notifications_impl.data

import io.paritytech.polkadotapp.common.data.os.OperatingSystem
import io.paritytech.polkadotapp.test_shared.any
import io.paritytech.polkadotapp.test_shared.assertFailure
import io.paritytech.polkadotapp.test_shared.assertSuccess
import io.paritytech.polkadotapp.test_shared.capture
import io.paritytech.polkadotapp.test_shared.whenever
import io.paritytech.polkadotapp.tools_push_notifications_impl.data.network.api.NotifyApi
import io.paritytech.polkadotapp.tools_push_notifications_impl.data.network.models.NotifyRequest
import io.paritytech.polkadotapp.tools_push_notifications_impl.data.network.models.NotifyResponse
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test
import org.mockito.ArgumentCaptor
import org.mockito.Mockito.mock
import org.mockito.Mockito.never
import org.mockito.Mockito.verify

class PushNotificationSenderTest {
    private val pushId = byteArrayOf(0x01, 0xAB.toByte())
    private val encryptedMessage = byteArrayOf(0x0C, 0xDE.toByte())

    private val notifyApi: NotifyApi = mock(NotifyApi::class.java)

    private val sender = PushNotificationSender(notifyApi = notifyApi)

    @Test
    fun `fails without calling notify api when operating system is unknown`() = runBlocking<Unit> {
        val result = send(OperatingSystem.UNKNOWN)

        assertFailure(result)
        verifyNotifyNotCalled()
    }

    @Test
    fun `fails when notify api responds with success false`() = runBlocking<Unit> {
        withNotifyResponse(success = false)

        val result = send(OperatingSystem.IOS)

        assertFailure(result)
    }

    @Test
    fun `sends ios platform and unprefixed hex when recipient is ios`() = runBlocking<Unit> {
        withNotifyResponse(success = true)

        val result = send(OperatingSystem.IOS, isVoIP = true)

        assertSuccess(result)
        verifyNotifySent(platform = "ios", voip = true)
    }

    @Test
    fun `sends android platform when recipient is android`() = runBlocking<Unit> {
        withNotifyResponse(success = true)

        val result = send(OperatingSystem.ANDROID, isVoIP = false)

        assertSuccess(result)
        verifyNotifySent(platform = "android", voip = false)
    }

    private suspend fun send(operatingSystem: OperatingSystem, isVoIP: Boolean = false): Result<Unit> = sender.send(
        platformToken = DEVICE_TOKEN,
        operatingSystem = operatingSystem,
        pushId = pushId,
        encryptedMessage = encryptedMessage,
        isVoIP = isVoIP
    )

    private suspend fun withNotifyResponse(success: Boolean) {
        val response = NotifyResponse(
            errors = null,
            failed = null,
            messageId = null,
            platform = "ios",
            sent = null,
            success = success
        )
        whenever(notifyApi.notify(any())).thenReturn(response)
    }

    private suspend fun verifyNotifyNotCalled() {
        verify(notifyApi, never()).notify(any())
    }

    private suspend fun verifyNotifySent(platform: String, voip: Boolean) {
        val captor: ArgumentCaptor<NotifyRequest> = ArgumentCaptor.forClass(NotifyRequest::class.java)
        verify(notifyApi).notify(capture(captor))
        val request = captor.value

        assertEquals(DEVICE_TOKEN, request.deviceToken)
        assertEquals(platform, request.platform)
        assertEquals("01ab", request.pushId)
        assertEquals("0cde", request.message)
        assertEquals(voip, request.voip)
    }

    private companion object {
        const val DEVICE_TOKEN = "device-token"
    }
}
