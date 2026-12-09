package io.paritytech.polkadotapp.feature_chats_impl.presentation.mediaViewer

import androidx.lifecycle.SavedStateHandle
import dagger.hilt.android.lifecycle.HiltViewModel
import io.paritytech.polkadotapp.common.data.time.TimeProvider
import io.paritytech.polkadotapp.common.presentation.formatters.time.TimeFormatter
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.common.presentation.sharing.SharingManager
import io.paritytech.polkadotapp.common.utils.ContentSharing
import io.paritytech.polkadotapp.common.utils.flowOf
import io.paritytech.polkadotapp.common.utils.inBackground
import io.paritytech.polkadotapp.common.utils.launchUnit
import io.paritytech.polkadotapp.common.utils.shareInBackground
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ChatFeedPayload
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ChatMessageUiModel
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.toOpenChatRequest
import io.paritytech.polkadotapp.feature_chats_impl.domain.mediaViewer.ChatMediaViewerInteractor
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.MediaType
import io.paritytech.polkadotapp.feature_chats_impl.domain.originDisplay.MessageOriginDisplayResolver
import io.paritytech.polkadotapp.feature_chats_impl.presentation.error.SaveToGalleryFailedPresentationError
import io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.models.toUi
import io.paritytech.polkadotapp.feature_chats_impl.presentation.mediaViewer.models.ChatMediaViewerUiState
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import javax.inject.Inject
import kotlin.time.ExperimentalTime
import io.paritytech.polkadotapp.common.R as RCommon

@OptIn(ExperimentalTime::class)
@HiltViewModel
class ChatMediaViewerViewModel @Inject constructor(
    savedStateHandle: SavedStateHandle,
    private val interactor: ChatMediaViewerInteractor,
    private val sharingManager: SharingManager,
    private val timeFormatter: TimeFormatter,
    private val timeProvider: TimeProvider
) : BaseViewModel() {
    private val openChatRequest = savedStateHandle.getPayload<ChatFeedPayload>().toOpenChatRequest()

    private val originDisplayResolver = flowOf { interactor.getMessageOriginDisplayResolver(openChatRequest) }
        .shareInBackground()

    private val viewedMessage = MutableStateFlow<ChatMessageUiModel.Multimedia?>(null)
    private val controlsVisible = MutableStateFlow(true)
    private val isSaving = MutableStateFlow(false)

    val state = combine(viewedMessage, controlsVisible, originDisplayResolver) { message, controlsVisible, resolver ->
        message?.toUiState(controlsVisible, resolver)
    }
        .inBackground()
        .stateIn(
            scope = this,
            started = SharingStarted.Eagerly,
            initialValue = null
        )

    fun onMediaClick(message: ChatMessageUiModel.Multimedia) {
        if (message.isOpenable()) {
            controlsVisible.value = true
            viewedMessage.value = message
        }
    }

    fun onViewerClick() {
        controlsVisible.update { !it }
    }

    fun onControlsVisibilityChange(visible: Boolean) {
        controlsVisible.value = visible
    }

    fun onSaveClick() = launchUnit {
        val message = viewedMessage.value ?: return@launchUnit
        val media = message.uri ?: return@launchUnit
        if (!isSaving.compareAndSet(expect = false, update = true)) return@launchUnit

        interactor.saveToGallery(media, message.mediaType())
            .onSuccess { showMessage(RCommon.string.chat_media_viewer_saved) }
            .onFailure { showPresentationError(SaveToGalleryFailedPresentationError(it)) }

        isSaving.value = false
    }

    fun onShareClick() {
        val message = viewedMessage.value ?: return
        val media = message.uri ?: return
        val file = interactor.getShareableFile(media, message.mediaType())

        sharingManager.shareContent(ContentSharing.file(uri = file.uri, mimeType = file.mimeType))
    }

    fun onCloseClick() {
        viewedMessage.value = null
    }

    private fun ChatMessageUiModel.Multimedia.mediaType(): MediaType {
        return when (type) {
            is ChatMessageUiModel.Multimedia.MultimediaType.Image -> MediaType.IMAGE
            is ChatMessageUiModel.Multimedia.MultimediaType.Video -> MediaType.VIDEO
        }
    }

    private fun ChatMessageUiModel.Multimedia.toUiState(
        controlsVisible: Boolean,
        resolver: MessageOriginDisplayResolver
    ): ChatMediaViewerUiState? {
        return uri?.let { media ->
            val sender = resolver.displayOf(origin)

            ChatMediaViewerUiState(
                messageId = id,
                media = media,
                mediaType = mediaType(),
                aspectRatio = (type as? ChatMessageUiModel.Multimedia.MultimediaType.Image)
                    ?.takeIf { it.width > 0 && it.height > 0 }
                    ?.let { it.width.toFloat() / it.height.toFloat() },
                senderName = sender.name,
                senderAvatar = if (origin is ChatMessageOrigin.User) null else sender.avatar.toUi(forceFresh = false),
                sentDate = timeFormatter.formatChatDateSeparator(timestamp, timeProvider.now().toEpochMilliseconds()),
                sentTime = timeFormatter.formatTime(timestamp),
                controlsVisible = controlsVisible
            )
        }
    }
}
