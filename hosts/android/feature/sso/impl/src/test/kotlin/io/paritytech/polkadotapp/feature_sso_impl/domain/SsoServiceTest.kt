package io.paritytech.polkadotapp.feature_sso_impl.domain

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.just
import io.mockk.mockk
import io.mockk.runs
import io.mockk.verify
import io.paritytech.polkadotapp.feature_products_api.domain.sso.AnsweredPairedHost
import io.paritytech.polkadotapp.feature_products_api.domain.sso.PairedHost
import io.paritytech.polkadotapp.feature_sso_impl.data.repository.SsoHandledRequestRepository
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.SsoCommunicationSession
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.SsoSessionManager
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.model.SsoHostMessage
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.model.SsoSessionId
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.SsoAccountHolderService
import uniffi.truapi.SsoRequestOutcome

@OptIn(ExperimentalCoroutinesApi::class)
class SsoServiceTest {
    private val sessionId = SsoSessionId("0a0b")
    private val core: SsoAccountHolderService = mockk()
    private val session: SsoCommunicationSession = mockk {
        every { sessionData } returns mockk {
            every { name } returns DESKTOP.name
            every { icon } returns DESKTOP.iconUrl
        }
        coEvery { coreService() } returns Result.success(core)
        every { post(any()) } returns Job()
    }
    private val incoming = MutableSharedFlow<SsoHostMessage>(extraBufferCapacity = 8)
    private val sessions: SsoSessionManager = mockk {
        coEvery { init() } just runs
        every { allMessages } returns incoming
        every { getSession(sessionId) } returns session
        coEvery { deleteSession(sessionId) } just runs
    }
    private val handled: SsoHandledRequestRepository = mockk {
        coEvery { wasHandled(any()) } returns false
        coEvery { markHandled(any()) } just runs
    }
    private val answeredPairedHost = AnsweredPairedHost()
    private val service = SsoService(sessions, handled, answeredPairedHost)

    /**
     * The core decodes the request, asks the user and signs. No confirmation it raises says which paired host
     * asked, so the host has to be named for as long as its request is being answered.
     */
    @Test
    fun `a request is answered by the core and its response posted to the host that asked`() = serving {
        val request = message("request")
        var namedOnConfirmations: PairedHost? = null
        every { core.handleSsoControl(request.bytes) } returns null
        coEvery { core.handleSsoRequest(request.bytes) } coAnswers {
            namedOnConfirmations = answeredPairedHost.current
            SsoRequestOutcome.Response(RESPONSE)
        }

        receive(request)

        verify { session.post(RESPONSE) }
        coVerify { handled.markHandled(request) }
        assertEquals(DESKTOP, namedOnConfirmations)
    }

    /** The transport redelivers what the other side never cleaned up, and a second answer would ask the user twice. */
    @Test
    fun `a message handled before never reaches the core`() = serving {
        val request = message("request")
        coEvery { handled.wasHandled(request) } returns true

        receive(request)

        coVerify(exactly = 0) { session.coreService() }
    }

    /** A request waits on the user for as long as they take, and the host may withdraw it meanwhile. */
    @Test
    fun `a cancel reaches the core while the request it withdraws waits on the user`() = serving {
        val request = message("request")
        val cancel = message("cancel")
        every { core.handleSsoControl(request.bytes) } returns null
        every { core.handleSsoControl(cancel.bytes) } returns SsoRequestOutcome.Ignored
        coEvery { core.handleSsoRequest(request.bytes) } coAnswers { CompletableDeferred<SsoRequestOutcome>().await() }

        receive(request, cancel)

        verify { core.handleSsoControl(cancel.bytes) }
        coVerify(exactly = 0) { core.handleSsoRequest(cancel.bytes) }
    }

    @Test
    fun `a host that ends the session has its pairing removed`() = serving {
        val disconnect = message("disconnect")
        every { core.handleSsoControl(disconnect.bytes) } returns null
        coEvery { core.handleSsoRequest(disconnect.bytes) } returns SsoRequestOutcome.Disconnected

        receive(disconnect)

        coVerify { sessions.deleteSession(sessionId) }
    }

    /**
     * The core refuses a transport whose keys are not the active wallet's own. The request stays unhandled, so
     * its redelivery is answered once the core accepts the binding.
     */
    @Test
    fun `a request the core cannot be bound for is left for its redelivery`() = serving {
        coEvery { session.coreService() } returns Result.failure(IllegalStateException("identity mismatch"))

        receive(message("request"))

        coVerify(exactly = 0) { handled.markHandled(any()) }
    }

    private fun serving(test: suspend TestScope.() -> Unit) = runTest(UnconfinedTestDispatcher()) {
        service.watchSsoEvents().launchIn(backgroundScope)
        test()
    }

    private fun receive(vararg messages: SsoHostMessage) = messages.forEach { check(incoming.tryEmit(it)) }

    private fun message(id: String) = SsoHostMessage(sessionId, id, id.encodeToByteArray())

    private companion object {
        val DESKTOP = PairedHost(name = "Desktop", iconUrl = "https://desktop.example/icon.png")
        val RESPONSE = "response".encodeToByteArray()
    }
}
