package io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat

import android.net.Uri
import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.viewModelScope
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.utils.InformationSize.Companion.bytes
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_impl.ChatsRouter
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.Chat
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatAvatar
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatDisplay
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ShareSessionId
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.SharedMedia
import io.paritytech.polkadotapp.feature_chats_impl.domain.shareToChat.ShareToChatInteractor
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.models.ShareRecipientsUiState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.models.ShareToChatUiState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.models.SharedMediaStatus
import io.paritytech.polkadotapp.test_shared.any
import io.paritytech.polkadotapp.test_shared.whenever
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.mockito.Mockito.mock
import org.mockito.Mockito.never
import org.mockito.Mockito.verify
import kotlin.time.Duration.Companion.seconds

private const val RECIPIENT_NAME = "alice"
private val SESSION_ID = ShareSessionId("session")
private val STATE_TIMEOUT = 1.seconds

@OptIn(ExperimentalCoroutinesApi::class)
class ShareToChatViewModelTest {
    private val chatId = ChatId.fromRawValue(RECIPIENT_NAME.encodeToByteArray())
    private val firstSource: Uri = mock()
    private val secondSource: Uri = mock()
    private val firstMedia = readyMedia(firstSource, position = 0)
    private val secondMedia = readyMedia(secondSource, position = 1)

    private val router: ChatsRouter = mock()

    private lateinit var interactor: FakeShareToChatInteractor
    private lateinit var viewModel: ShareToChatViewModel

    @Before
    fun setUp() {
        Dispatchers.setMain(UnconfinedTestDispatcher())
    }

    @After
    fun tearDown() {
        viewModel.viewModelScope.cancel()
        Dispatchers.resetMain()
    }

    @Test
    fun `failed items are flagged and the chat stays closed when some items fail to send`() = runBlocking<Unit> {
        createViewModel(staged = listOf(firstMedia, secondMedia), sendResults = failingOnce(secondSource))
        openConfirmation()

        viewModel.onSendClick()

        val state = awaitRetryOffered()
        assertEquals(listOf(SharedMediaStatus.SENT, SharedMediaStatus.FAILED), state.mediaStatuses())
        verifyChatNotOpened()
    }

    @Test
    fun `only the failed items are sent again when retrying`() = runBlocking<Unit> {
        createViewModel(staged = listOf(firstMedia, secondMedia), sendResults = failingOnce(secondSource))
        openConfirmation()
        viewModel.onSendClick()
        awaitRetryOffered()

        viewModel.onSendClick()

        awaitAllSent()
        assertEquals(listOf(firstSource, secondSource, secondSource), interactor.sentSources)
        verifyChatOpened()
    }

    @Test
    fun `items are not sent again when they were sent before the process was recreated`() = runBlocking<Unit> {
        val staged = listOf(firstMedia, secondMedia)
        val savedStateHandle = savedStateHandle(staged)
        createViewModel(staged = staged, sendResults = failingOnce(secondSource), savedStateHandle = savedStateHandle)
        openConfirmation()
        viewModel.onSendClick()
        awaitRetryOffered()
        viewModel.viewModelScope.cancel()

        createViewModel(staged = staged, savedStateHandle = savedStateHandle)
        openConfirmation()
        viewModel.onSendClick()

        awaitAllSent()
        assertEquals(listOf(secondSource), interactor.sentSources)
    }

    @Test
    fun `rejected items are skipped when sending`() = runBlocking<Unit> {
        val rejected = SharedMedia.Rejected(secondSource, SharedMedia.RejectionReason.Unreadable)
        createViewModel(staged = listOf(firstMedia, rejected))
        openConfirmation()

        viewModel.onSendClick()

        awaitState { it.mediaStatuses().first() == SharedMediaStatus.SENT }
        assertEquals(listOf(firstSource), interactor.sentSources)
        verifyChatOpened()
    }

    @Test
    fun `the staged share is discarded when every item is sent`() = runBlocking<Unit> {
        createViewModel(staged = listOf(firstMedia, secondMedia))
        openConfirmation()

        viewModel.onSendClick()

        awaitAllSent()
        assertEquals(listOf(SESSION_ID), interactor.discardedSessions)
    }

    @Test
    fun `back does nothing when it is pressed while the sent share is cleaned up`() = runBlocking<Unit> {
        createViewModel(staged = listOf(firstMedia))
        openConfirmation()
        val discardHeld = CompletableDeferred<Unit>()
        interactor.discardGate = discardHeld
        viewModel.onSendClick()
        awaitState { it.mediaStatuses().all { status -> status == SharedMediaStatus.SENT } }

        viewModel.onBackClick()
        discardHeld.complete(Unit)

        verify(router, never()).back()
        verifyChatOpened()
        assertEquals(listOf(SESSION_ID), interactor.discardedSessions)
    }

    @Test
    fun `back closes the screen when the chat did not open after sending`() = runBlocking<Unit> {
        createViewModel(staged = listOf(firstMedia))
        openConfirmation()
        viewModel.onSendClick()
        awaitState { !it.isSending && it.mediaStatuses().all { status -> status == SharedMediaStatus.SENT } }

        viewModel.onBackClick()

        verifyClosed()
    }

    @Test
    fun `the staged share is kept when some items fail to send`() = runBlocking<Unit> {
        createViewModel(staged = listOf(firstMedia, secondMedia), sendResults = failingOnce(secondSource))
        openConfirmation()

        viewModel.onSendClick()

        awaitRetryOffered()
        assertEquals(emptyList<ShareSessionId>(), interactor.discardedSessions)
    }

    @Test
    fun `the staged share is discarded when leaving with back`() = runBlocking<Unit> {
        createViewModel(staged = listOf(firstMedia))
        awaitState { it.recipients !is ShareRecipientsUiState.Loading }

        viewModel.onBackClick()

        assertEquals(listOf(SESSION_ID), interactor.discardedSessions)
        verifyClosed()
    }

    private suspend fun openConfirmation() {
        awaitState { it.recipients !is ShareRecipientsUiState.Loading }
        viewModel.onRecipientClick(chatId)
        awaitState { it.confirmation?.sendAction?.enabled == true }
    }

    private suspend fun awaitRetryOffered(): ShareToChatUiState {
        return awaitState { !it.isSending && it.confirmation?.sendAction?.isRetry == true }
    }

    private suspend fun awaitAllSent(): ShareToChatUiState {
        return awaitState { state -> state.mediaStatuses().all { it == SharedMediaStatus.SENT } }
    }

    private suspend fun awaitState(predicate: (ShareToChatUiState) -> Boolean): ShareToChatUiState {
        return withTimeout(STATE_TIMEOUT) { viewModel.state.first(predicate) }
    }

    private fun verifyChatOpened() {
        verify(router).openChatFeed(any())
    }

    private fun verifyChatNotOpened() {
        verify(router, never()).openChatFeed(any())
    }

    private fun verifyClosed() {
        verify(router).back()
    }

    private fun ShareToChatUiState.mediaStatuses(): List<SharedMediaStatus> {
        return confirmation?.media?.map { it.status }.orEmpty()
    }

    private fun failingOnce(source: Uri): Map<Uri, ArrayDeque<Result<Unit>>> {
        return mapOf(source to ArrayDeque(listOf(Result.failure(IllegalStateException()), Result.success(Unit))))
    }

    private fun createViewModel(
        staged: List<SharedMedia>,
        sendResults: Map<Uri, ArrayDeque<Result<Unit>>> = emptyMap(),
        savedStateHandle: SavedStateHandle = savedStateHandle(staged),
    ) {
        interactor = FakeShareToChatInteractor(chats = listOf(recipientChat()), staged = staged, sendResults = sendResults)

        viewModel = ShareToChatViewModel(
            savedStateHandle = savedStateHandle,
            interactor = interactor,
            router = router,
        )
    }

    private fun savedStateHandle(staged: List<SharedMedia>): SavedStateHandle {
        val payload = ShareToChatPayload(sessionId = SESSION_ID.value, sources = staged.map { it.source }, declaredMimeType = null)
        return SavedStateHandle(mapOf(ShareToChatPayload::class.java.name to payload))
    }

    private fun recipientChat(): Chat {
        val chat: Chat = mock()
        whenever(chat.id).thenReturn(chatId)
        whenever(chat.display).thenReturn(ChatDisplay(RECIPIENT_NAME, ChatAvatar.Account(RECIPIENT_NAME, themeSeed = ByteArray(32) { 1 })))
        return chat
    }

    private fun readyMedia(source: Uri, position: Int) = SharedMedia.Ready(
        source = source,
        position = position,
        stagedUri = source,
        mimeType = "image/jpeg",
        size = 100.bytes,
    )
}

// A fake rather than a mock: the same item answers differently across sends, which is what retry depends on.
private class FakeShareToChatInteractor(
    private val chats: List<Chat>,
    private val staged: List<SharedMedia>,
    private val sendResults: Map<Uri, ArrayDeque<Result<Unit>>>,
) : ShareToChatInteractor {
    val sentSources = mutableListOf<Uri>()
    val discardedSessions = mutableListOf<ShareSessionId>()
    var discardGate: CompletableDeferred<Unit>? = null

    context(_: ComputationalScope)
    override fun subscribeEligibleChats(): Flow<List<Chat>> = flowOf(chats)

    override fun observeCanReceiveMedia(chatId: ChatId): Flow<Boolean> = flowOf(true)

    override fun stageMedia(sessionId: ShareSessionId, sources: List<Uri>, declaredMimeType: String?): Flow<List<SharedMedia>> {
        return flowOf(staged)
    }

    override suspend fun send(chatId: ChatId, sessionId: ShareSessionId, media: SharedMedia.Ready): Result<Unit> {
        sentSources += media.source
        return sendResults[media.source]?.removeFirstOrNull() ?: Result.success(Unit)
    }

    override suspend fun discard(sessionId: ShareSessionId) {
        discardedSessions += sessionId
        discardGate?.await()
    }
}
