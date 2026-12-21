package io.paritytech.polkadotapp.feature_chats_impl.presentation.feed

import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.viewModelScope
import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.common.presentation.clipboard.ClipboardService
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModelEvent
import io.paritytech.polkadotapp.common.utils.permissions.PermissionAsker
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRequest
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ContactWithChatRequest
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ChatFeedPayload
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ChatMessageUiModel
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.MessageAction
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ReplyPreview
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.toOpenChatRequest
import io.paritytech.polkadotapp.feature_chats_impl.ChatsRouter
import io.paritytech.polkadotapp.feature_chats_impl.domain.error.QuotedMessageUnavailableError
import io.paritytech.polkadotapp.feature_chats_impl.domain.interactors.ChatFeedInteractor
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatAvatar
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatDisplay
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ChatUserInputState
import io.paritytech.polkadotapp.feature_chats_impl.domain.originDisplay.MessageOriginDisplayResolver
import io.paritytech.polkadotapp.feature_chats_impl.domain.usecase.SubscribeUserInputStateUseCase
import io.paritytech.polkadotapp.feature_chats_impl.presentation.error.QuotedMessageUnavailablePresentationError
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.draft.ChatDraftController
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.mappers.ChatMessageUiMapper
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.ChatInputUiState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.ChatMenuType
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.ChatSendMessageInputState
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.InputMessageRelation
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.utils.AttachmentExecutor
import io.paritytech.polkadotapp.test_shared.TestCoroutineDispatchers
import io.paritytech.polkadotapp.test_shared.any
import io.paritytech.polkadotapp.test_shared.eq
import io.paritytech.polkadotapp.test_shared.whenever
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.mockito.Mockito.RETURNS_DEFAULTS
import org.mockito.Mockito.mock
import org.mockito.Mockito.never
import org.mockito.Mockito.timeout
import org.mockito.Mockito.verify
import org.mockito.Mockito.withSettings
import uniffi.truapi.NativeChatRefusal
import uniffi.truapi.NativeChatRefusedAction
import kotlin.time.Duration.Companion.seconds
import io.paritytech.polkadotapp.common.R as RCommon

private const val USERNAME = "Maxwell.42"
private val STATE_TIMEOUT = 1.seconds

@OptIn(ExperimentalCoroutinesApi::class)
class ChatFeedViewModelTest {
    private val contactAccountId: AccountId = ByteArray(32) { 7 }.toDataByteArray()
    private val chatDisplay = MutableSharedFlow<Result<ChatDisplay>>(replay = 1)
    private val userInputState = MutableStateFlow<ChatUserInputState>(ChatUserInputState.AcceptChatRequest)

    private val router: ChatsRouter = mock(ChatsRouter::class.java)
    private val interactor: ChatFeedInteractor = mockWithIdleFlows()
    private val draftControllerFactory: ChatDraftController.Factory = mock(ChatDraftController.Factory::class.java)
    private val messageUiMapper: ChatMessageUiMapper = mock(ChatMessageUiMapper::class.java)

    private lateinit var viewModel: ChatFeedViewModel

    @Before
    fun setUp() = runBlocking<Unit> {
        Dispatchers.setMain(UnconfinedTestDispatcher())
        whenever(interactor.observeChatDisplay(any())).thenReturn(chatDisplay)
        whenever(interactor.subscribeUserInputState(any())).thenReturn(userInputState)
        whenever(interactor.declineIncomingRequest(any())).thenReturn(Result.success(Unit))
        whenever(draftControllerFactory.create(any(), any(), any())).thenReturn(mock(ChatDraftController::class.java))
        viewModel = createViewModel()
        viewModel.setChatActive()
        withLoadedChatDisplay()
    }

    @After
    fun tearDown() = runBlocking<Unit> {
        viewModel.viewModelScope.coroutineContext.job.cancelAndJoin()
        Dispatchers.resetMain()
    }

    @Test
    fun `a retained room stops observing when hidden and resumes only once`() = runBlocking<Unit> {
        viewModel.viewModelScope.coroutineContext.job.cancelAndJoin()
        viewModel = createViewModel(ChatFeedPayload.existingChat(ChatId.forExtensionRoom("extension", "room")))
        viewModel.setChatActive()
        withLoadedChatDisplay()
        viewModel.setChatInactive()
        withTimeout(STATE_TIMEOUT) {
            chatDisplay.subscriptionCount.first { it == 0 }
            userInputState.subscriptionCount.first { it == 0 }
        }
        viewModel.setChatActive()
        viewModel.setChatActive()
        withTimeout(STATE_TIMEOUT) {
            chatDisplay.subscriptionCount.first { it == 1 }
            userInputState.subscriptionCount.first { it == 1 }
        }
    }

    @Test
    fun `an incoming request cancelled while hidden does not become a new outgoing request`() = runBlocking<Unit> {
        viewModel.viewModelScope.coroutineContext.job.cancelAndJoin()
        val request = ChatRequest(
            "welcome", contactAccountId, 1, ChatRequest.Direction.INCOMING,
            ChatRequest.Status.PENDING, ChatRequest.Delivery.DeliveredUntracked, null,
        )
        val contact = MutableStateFlow<ContactWithChatRequest?>(ContactWithChatRequest(mockk(), request))
        val input = SubscribeUserInputStateUseCase(
            chatEngine = mockk(),
            contactsRepository = mockk { every { subscribeContactWithChatRequest(contactAccountId) } returns contact },
            chatRequestRepository = mockk { coEvery { getById(request.id) } returns request.copy(status = ChatRequest.Status.CANCELLED) },
            identitySigningConsent = mockk { every { subscribe(contactAccountId) } returns flowOf(null) },
        )
        val payload = ChatFeedPayload.existingContactChat(contactAccountId)
        whenever(interactor.subscribeUserInputState(any())).thenReturn(input(payload.toOpenChatRequest()))
        viewModel = createViewModel(payload)
        viewModel.setChatActive()
        withTimeout(STATE_TIMEOUT) { viewModel.chatInputUiState.first { it is ChatInputUiState.AcceptChatRequest } }
        viewModel.setChatInactive()
        withTimeout(STATE_TIMEOUT) { chatDisplay.subscriptionCount.first { it == 0 } }
        contact.value = null
        viewModel.setChatActive()
        withTimeout(STATE_TIMEOUT) { viewModel.chatInputUiState.first { it is ChatInputUiState.ChatRequestCancelled } }
        verify(router, never()).back()
    }

    @Test
    fun `an invalid new request on an existing DM does not discard the draft`() = runBlocking<Unit> {
        viewModel.onMessageChange("draft")
        userInputState.value = ChatUserInputState.SendChatRequest
        withTimeout(STATE_TIMEOUT) {
            viewModel.chatInputUiState.first {
                it is ChatInputUiState.SendMessage && it.isChatRequest && it.messageState.inputMessage == "draft"
            }
        }
        viewModel.onSendMessageClick()
        userInputState.value = ChatUserInputState.SendMessage(ChatUserInputState.SendMessage.Payment.NotAvailable, true)
        val restored = withTimeout(STATE_TIMEOUT) {
            viewModel.chatInputUiState.first { it is ChatInputUiState.SendMessage && !it.isChatRequest }
        }
        assertEquals("draft", (restored as ChatInputUiState.SendMessage).messageState.inputMessage)
    }

    // A product can delete the quoted message while the user writes the reply. The reply must not go out
    // without its quote, and the user must get the text back with the reason, not lose it.
    @Test
    fun `a reply whose quoted message was deleted keeps the draft and tells the user`() = runBlocking<Unit> {
        viewModel.viewModelScope.coroutineContext.job.cancelAndJoin()
        val room = ChatId.forExtensionRoom("extension", "room")
        val quoted = mock(ChatMessageUiModel.Unsupported::class.java)
        val reply = InputMessageRelation.Reply(ReplyPreview("product-1", USERNAME, ReplyPreview.Content.Text("question")))
        whenever(interactor.getMessageOriginDisplayResolver(any())).thenReturn(mock(MessageOriginDisplayResolver::class.java))
        whenever(messageUiMapper.createReplyRelationFor(eq<ChatMessageUiModel>(quoted), any())).thenReturn(reply)
        whenever(interactor.sendTextMessage(room, "answer", "product-1")).thenAnswer { throw QuotedMessageUnavailableError() }
        viewModel = createViewModel(ChatFeedPayload.existingChat(room))
        viewModel.setChatActive()
        withLoadedChatDisplay()
        userInputState.value = ChatUserInputState.SendMessage(ChatUserInputState.SendMessage.Payment.NotAvailable, true)
        viewModel.onMessageAction(MessageAction.Reply(quoted))
        viewModel.onMessageChange("answer")
        withTimeout(STATE_TIMEOUT) {
            viewModel.chatInputUiState.first {
                it is ChatInputUiState.SendMessage && it.messageState == ChatSendMessageInputState("answer", reply)
            }
        }

        viewModel.onSendMessageClick()

        val event = withTimeout(STATE_TIMEOUT) { viewModel.events.first { it is BaseViewModelEvent.PresentationError } }
        assertTrue((event as BaseViewModelEvent.PresentationError).error is QuotedMessageUnavailablePresentationError)
        withTimeout(STATE_TIMEOUT) {
            viewModel.chatInputUiState.first {
                it is ChatInputUiState.SendMessage && it.messageState == ChatSendMessageInputState("answer", InputMessageRelation.None)
            }
        }
    }

    @Test
    fun `decline asks first and declines once on confirm`() = runBlocking<Unit> {
        viewModel.onDeclineChatRequest()
        assertDeclineConfirmationShown()
        verifyNotDeclined()

        viewModel.onDeclineChatRequestConfirm()
        viewModel.onDeclineChatRequestConfirm()

        verify(interactor).declineIncomingRequest(eq(contactAccountId))

        userInputState.value = ChatUserInputState.ChatRemoved
        verify(router, timeout(STATE_TIMEOUT.inWholeMilliseconds)).back()
    }

    private suspend fun withLoadedChatDisplay() {
        chatDisplay.emit(Result.success(ChatDisplay(USERNAME, ChatAvatar.Account(USERNAME, themeSeed = contactAccountId.value))))
        withTimeout(STATE_TIMEOUT) { viewModel.chatDisplay.first { it is LoadingState.Loaded } }
    }

    private suspend fun assertDeclineConfirmationShown() {
        val state = withTimeout(STATE_TIMEOUT) { viewModel.menuState.first { it.isVisible } }
        assertEquals(ChatMenuType.DeclineRequestConfirmation(USERNAME), state.type)
    }

    @Test
    fun `the open room shows why the product refused, and a hidden room shows nothing`() = runBlocking<Unit> {
        val room = ChatId.forExtensionRoom("extension", "room")
        val refusals = MutableSharedFlow<NativeChatRefusal>()
        whenever(interactor.observeRefusals(room)).thenReturn(refusals)
        viewModel.viewModelScope.coroutineContext.job.cancelAndJoin()
        viewModel = createViewModel(ChatFeedPayload.existingChat(room))
        viewModel.setChatActive()
        withTimeout(STATE_TIMEOUT) { refusals.subscriptionCount.first { it == 1 } }

        val shown = async(start = CoroutineStart.UNDISPATCHED) {
            viewModel.events.take(2).map { event ->
                when (event) {
                    is BaseViewModelEvent.Message -> event.message
                    is BaseViewModelEvent.ResourceMessage -> event.messageRes
                    else -> event
                }
            }.toList()
        }
        refusals.emit(NativeChatRefusal("m1", NativeChatRefusedAction.MESSAGE, "No links, please."))
        refusals.emit(NativeChatRefusal("m2", NativeChatRefusedAction.EDIT, null))
        withTimeout(STATE_TIMEOUT) { shown.await() }
        viewModel.setChatInactive()

        assertEquals(listOf<Any>("No links, please.", RCommon.string.chat_refused_edit), shown.await())
        withTimeout(STATE_TIMEOUT) { refusals.subscriptionCount.first { it == 0 } }
    }

    @Test
    fun `failed send actions use the selected id in this room and never compose a second send`() = runBlocking<Unit> {
        val room = ChatId.forExtensionRoom("extension", "room")
        whenever(interactor.retryFailedSend(room, "again")).thenReturn(true)
        whenever(interactor.sendFailedTextAgain(room, "stale")).thenReturn(true)
        whenever(interactor.discardFailedSend(room, "discard")).thenReturn(false)
        viewModel.viewModelScope.coroutineContext.job.cancelAndJoin()
        viewModel = createViewModel(ChatFeedPayload.existingChat(room))
        viewModel.setChatActive()
        fun message(messageId: String) = mockk<ChatMessageUiModel.Text> { every { id } returns messageId }

        viewModel.onMessageAction(MessageAction.RetryFailedSend(message("again")))
        viewModel.onMessageAction(MessageAction.SendFailedTextAgain(message("stale")))
        viewModel.onMessageAction(MessageAction.DiscardFailedSend(message("discard")))

        verify(interactor).retryFailedSend(room, "again")
        verify(interactor).sendFailedTextAgain(room, "stale")
        verify(interactor).discardFailedSend(room, "discard")
        verify(interactor, never()).discardFailedSend(room, "stale")
    }

    private suspend fun verifyNotDeclined() {
        verify(interactor, never()).declineIncomingRequest(any())
    }

    private fun createViewModel(payload: ChatFeedPayload = ChatFeedPayload.existingContactChat(contactAccountId)) = ChatFeedViewModel(
        savedStateHandle = SavedStateHandle(
            mapOf(ChatFeedPayload::class.java.name to payload)
        ),
        router = router,
        interactor = interactor,
        messageUiMapper = messageUiMapper,
        clipboardService = mock(ClipboardService::class.java),
        menuActionsProvider = mock(ChatMenuActionsProvider::class.java),
        permissionAsker = mock(PermissionAsker::class.java),
        attachmentExecutor = mock(AttachmentExecutor::class.java),
        dispatchers = TestCoroutineDispatchers(Dispatchers.Unconfined),
        draftControllerFactory = draftControllerFactory,
        callStateTracker = mockWithIdleFlows()
    )

    private inline fun <reified T> mockWithIdleFlows(): T = mock(
        T::class.java,
        withSettings().defaultAnswer { invocation ->
            if (Flow::class.java.isAssignableFrom(invocation.method.returnType)) emptyFlow<Any>() else RETURNS_DEFAULTS.answer(invocation)
        }
    )
}
