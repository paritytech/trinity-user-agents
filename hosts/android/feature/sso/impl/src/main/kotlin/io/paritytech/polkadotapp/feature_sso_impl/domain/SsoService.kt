package io.paritytech.polkadotapp.feature_sso_impl.domain

import io.paritytech.polkadotapp.common.utils.flowOfAll
import io.paritytech.polkadotapp.feature_products_api.domain.sso.AnsweredPairedHost
import io.paritytech.polkadotapp.feature_products_api.domain.sso.PairedHost
import io.paritytech.polkadotapp.feature_sso_impl.data.repository.SsoHandledRequestRepository
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.SsoCommunicationSession
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.SsoSessionManager
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.model.SsoHostMessage
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.model.SsoSessionId
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.flow.onEach
import timber.log.Timber
import uniffi.truapi.SsoAccountHolderService
import uniffi.truapi.SsoRequestOutcome
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class SsoService @Inject constructor(
    private val ssoSessionManager: SsoSessionManager,
    private val ssoHandledRequestRepository: SsoHandledRequestRepository,
    private val answeredPairedHost: AnsweredPairedHost,
) {
    fun watchSsoEvents(): Flow<*> {
        return flowOfAll {
            ssoSessionManager.init()

            ssoSessionManager.allMessages
        }
            .mapNotNull { message -> requestToAnswer(message) }
            // An answer waits on the user, and a Cancel has to reach the core while it does.
            .buffer(Channel.UNLIMITED)
            .onEach { request -> answer(request) }
    }

    suspend fun disconnectSession(sessionId: SsoSessionId) {
        ssoSessionManager.disconnectSession(sessionId)
    }

    // CommunicationSession may re-deliver messages that the other side never cleaned up, so we
    // de-duplicate by message id (persisted across restarts) and process each one at most once.
    private suspend fun requestToAnswer(message: SsoHostMessage): SsoRequest? {
        if (ssoHandledRequestRepository.wasHandled(message)) {
            Timber.d("Skipping already handled SSO message ${message.id}")
            return null
        }

        val session = ssoSessionManager.getSession(message.sessionId)
        if (session == null) {
            Timber.w("Session id ${message.sessionId} was not found")
            return null
        }

        val coreService = session.coreService().getOrElse { error ->
            Timber.e(error, "SSO binding failed for ${session.sessionData.name}")
            return null
        }

        // Marked whatever the core made of it: a message the core fails on would fail again on every redelivery.
        val needsAnswer = runCatching { coreService.handleSsoControl(message.bytes) == null }
            .onFailure { Timber.e(it, "Invalid SSO message ${message.id} from ${session.sessionData.name}") }
            .getOrDefault(false)
        ssoHandledRequestRepository.markHandled(message)

        return SsoRequest(message, session, coreService).takeIf { needsAnswer }
    }

    private suspend fun answer(request: SsoRequest) {
        val host = request.session.sessionData

        val outcome = try {
            answeredPairedHost.answering(PairedHost(host.name, host.icon)) {
                request.coreService.handleSsoRequest(request.message.bytes)
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Exception) {
            Timber.e(failure, "SSO request ${request.message.id} from ${host.name} was not answered")
            return
        }

        when (outcome) {
            is SsoRequestOutcome.Response -> request.session.post(outcome.message)

            SsoRequestOutcome.Disconnected -> {
                Timber.d("Disconnected received from ${host.name}")
                ssoSessionManager.deleteSession(request.message.sessionId)
            }

            SsoRequestOutcome.Ignored -> Timber.d("SSO message ${request.message.id} from ${host.name} needs no response")
        }
    }

    private class SsoRequest(
        val message: SsoHostMessage,
        val session: SsoCommunicationSession,
        val coreService: SsoAccountHolderService,
    )
}
