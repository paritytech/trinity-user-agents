package io.paritytech.polkadotapp.feature_sso_impl.domain

import io.mockk.Runs
import io.mockk.coEvery
import io.mockk.every
import io.mockk.just
import io.mockk.mockk
import io.paritytech.polkadotapp.common.domain.model.DataByteArray
import io.paritytech.polkadotapp.feature_products_api.domain.accountsProtocol.AccountsProtocol
import io.paritytech.polkadotapp.feature_products_api.domain.accountsProtocol.GetAliasError
import io.paritytech.polkadotapp.feature_products_api.model.signing.SignedTransaction
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningPrompts
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningRequestBody
import io.paritytech.polkadotapp.feature_sso_impl.data.repository.SsoHandledRequestRepository
import io.paritytech.polkadotapp.feature_sso_impl.domain.model.SsoSessionData
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.SsoCommunicationSession
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.SsoSessionManager
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.model.SsoSessionId
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.model.SsoSessionRequest
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.model.SsoSessionResponse
import io.paritytech.polkadotapp.feature_sso_impl.domain.signTransaction.SsoSigningContext
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SsoServiceSigningTest {
    private val sessionId = SsoSessionId("session")
    private val sent = mutableListOf<SsoSessionResponse.Content>()
    private val sessionData = mockk<SsoSessionData> {
        every { name } returns "desktop"
        every { icon } returns ""
    }
    private val session = mockk<SsoCommunicationSession> {
        every { sessionData } returns this@SsoServiceSigningTest.sessionData
        coEvery { sendResponseAndAwaitSent(any()) } answers {
            sent += firstArg<SsoSessionResponse>().content
            Result.success(Unit)
        }
    }
    private val requests = MutableSharedFlow<SsoSessionRequest>()
    private val sessionManager = mockk<SsoSessionManager> {
        coEvery { init() } just Runs
        every { allMessages } returns requests
        every { getSession(sessionId) } returns session
        coEvery { awaitSession(sessionId) } returns session
    }
    private val handledRequests = mockk<SsoHandledRequestRepository> {
        coEvery { wasHandled(any()) } returns false
        coEvery { markHandled(any()) } just Runs
    }
    private val accountsProtocol = mockk<AccountsProtocol> {
        coEvery { getContextualAlias(any(), any(), any(), any()) } returns Result.failure(GetAliasError.Unknown("no ring"))
    }
    private val signingPrompts = SigningPrompts(mockk { coEvery { openSignTransaction() } returns true })
    private val service = SsoService(
        ssoSessionManager = sessionManager,
        signingPrompts = signingPrompts,
        accountsProtocol = accountsProtocol,
        ssoHandledRequestRepository = handledRequests,
        productRequestAccountResolver = mockk(),
        productAccountIdProvider = mockk(),
    )

    private fun signingRequest() = SsoSessionRequest(
        sessionId,
        requestId = "sign",
        content = SsoSessionRequest.Content.SigningRequest(mockk<SigningRequestBody.Raw>(relaxed = true)),
    )

    private fun aliasRequest() = SsoSessionRequest(
        sessionId,
        requestId = "alias",
        content = SsoSessionRequest.Content.AliasRequest(mockk(), mockk(), mockk(), mockk()),
    )

    @Test
    fun `a request is answered while a signing sheet is open`() = runTest {
        service.watchSsoEvents().launchIn(backgroundScope)
        runCurrent()

        requests.emit(signingRequest())
        runCurrent()
        val sheet = checkNotNull(signingPrompts.current).also { it.markShown() }
        requests.emit(aliasRequest())
        runCurrent()

        assertFalse(sheet.isAnswered)
        assertTrue(sent.single() is SsoSessionResponse.Content.FailedToGetAlias)

        sheet.dismiss()
        runCurrent()

        assertTrue(sent.last() is SsoSessionResponse.Content.FailedToSignTransaction)
    }

    @Test
    fun `an approval whose response cannot be sent stays on the sheet`() = runTest {
        val sendFailure = IllegalStateException("offline")
        val context = SsoSigningContext(
            sessionData = sessionData,
            signingRequestBody = mockk<SigningRequestBody.Raw>(relaxed = true),
            signingAccount = mockk(),
            respond = { Result.failure(sendFailure) },
        )

        val approved = context.approve { Result.success(SignedTransaction.Raw(DataByteArray(ByteArray(64)))) }

        assertEquals(sendFailure, approved.exceptionOrNull())
        assertFalse(context.isAnswered)
    }
}
