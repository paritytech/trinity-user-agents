package io.paritytech.polkadotapp.feature_sso_impl.domain.session

import io.paritytech.polkadotapp.common.utils.InformationSize.Companion.bytes
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.mapError
import io.paritytech.polkadotapp.feature_sso_impl.data.model.scale.session.decodeAlwaysDecodableSsoMessagePart
import io.paritytech.polkadotapp.feature_sso_impl.domain.model.SsoSessionData
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.model.SendMessageError
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.model.SsoHostMessage
import io.paritytech.polkadotapp.feature_statement_store_api.domain.CommunicationSession
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.CommunicationSessionEvent
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.EncodedMessage
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.launch
import timber.log.Timber
import uniffi.truapi.SsoAccountHolderService

class SsoCommunicationSession(
    scope: CoroutineScope,
    private val session: SsoSessionData,
    private val communicationSession: CommunicationSession,
    private val openCoreService: suspend () -> Result<SsoAccountHolderService>,
) : CoroutineScope by scope {
    val id = session.id

    val sessionData: SsoSessionData
        get() = session

    private val _messages = MutableSharedFlow<SsoHostMessage>()
    val messages: Flow<SsoHostMessage> = _messages.asSharedFlow()

    private val sentMessagesStream = MutableSharedFlow<SentMessageOutcome>(replay = 1, extraBufferCapacity = 10, onBufferOverflow = BufferOverflow.DROP_OLDEST)

    private var coreService: SsoAccountHolderService? = null

    init {
        subscribeSessionEvents()
    }

    private fun subscribeSessionEvents() {
        communicationSession
            .subscribeEvents()
            .onEach { event ->
                when (event) {
                    is CommunicationSessionEvent.NewMessagesReceived -> {
                        handleNewMessagesReceived(event.messages)
                    }

                    is CommunicationSessionEvent.SessionFailed -> {
                        Timber.e(event.error, "SSO session failed for ${session.name}")
                    }

                    is CommunicationSessionEvent.MessagesSentSuccessfully -> {
                        emitSentOutcomes(event.messages, Result.success(Unit))
                    }

                    is CommunicationSessionEvent.MessagesFailedToSend -> {
                        emitSentOutcomes(event.messages, Result.failure(SendMessageError.SubmissionFailed(event.error)))
                    }

                    is CommunicationSessionEvent.MessageIsTooLarge -> {
                        val requestedSize = event.message.size.bytes
                        emitSentOutcome(event.message, Result.failure(SendMessageError.MessageTooLarge(requestedSize, event.maxAllowedSize)))
                    }

                    else -> {
                        // Other events not needed for SSO
                    }
                }
            }
            .launchIn(this)
    }

    private suspend fun emitSentOutcomes(messages: List<EncodedMessage>, result: Result<Unit>) {
        messages.forEach { emitSentOutcome(it, result) }
    }

    private suspend fun emitSentOutcome(message: EncodedMessage, result: Result<Unit>) {
        message.decodeAlwaysDecodableSsoMessagePart()
            .onSuccess { decodableSsoMessagePart ->
                sentMessagesStream.emit(SentMessageOutcome(decodableSsoMessagePart.id, result))
            }
    }

    private suspend fun handleNewMessagesReceived(messages: List<EncodedMessage>) {
        for (message in messages) {
            message.decodeAlwaysDecodableSsoMessagePart()
                .onSuccess { decodableSsoMessagePart ->
                    _messages.emit(SsoHostMessage(session.id, decodableSsoMessagePart.id, message))
                }
                .onFailure { error ->
                    Timber.e(error, "Failed to read SSO message id for session ${session.name}")
                }
        }
    }

    /** The core's side of this paired host, opened on first use. A failed open is tried again by the next call. */
    suspend fun coreService(): Result<SsoAccountHolderService> {
        coreService?.let { return Result.success(it) }

        return openCoreService().onSuccess { coreService = it }
    }

    /** Posts [message] without holding the caller until the statement store has taken it. */
    fun post(message: EncodedMessage) = launch {
        sendAndAwaitSent(message).logFailure("Failed to post SSO message to ${session.name}")
    }

    suspend fun sendAndAwaitSent(message: EncodedMessage): Result<Unit> {
        return message.decodeAlwaysDecodableSsoMessagePart()
            .mapCatching { decodableSsoMessagePart ->
                communicationSession.sendMessage(message)
                decodableSsoMessagePart.id
            }
            .mapError(SendMessageError::SubmissionFailed)
            .flatMap { messageId -> awaitSent(messageId) }
    }

    fun dispose() {
        cancel()
    }

    private suspend fun awaitSent(messageId: String): Result<Unit> {
        val outcome = sentMessagesStream.first { it.messageId == messageId }
        return outcome.result
    }

    private class SentMessageOutcome(
        val messageId: String,
        val result: Result<Unit>,
    )
}
