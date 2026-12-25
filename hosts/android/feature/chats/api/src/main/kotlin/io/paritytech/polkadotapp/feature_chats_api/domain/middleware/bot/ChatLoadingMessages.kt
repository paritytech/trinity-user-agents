package io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot

import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageId

/** The messages of one open chat that have nothing to draw yet, so that the whole chat shows a single spinner. */
@Stable
class ChatLoadingMessages {
    private val loading = mutableStateListOf<Any>()

    /** The keys of the items on screen, set by the feed that lays them out. */
    var visibleItemKeys: () -> List<Any> by mutableStateOf({ emptyList() })

    /** Whether a message on screen is loading; anything else in the chat then leaves the spinner to the messages. */
    val anyVisible: Boolean by derivedStateOf { loading.isNotEmpty() && visibleItemKeys().any { it in loading } }

    /** Whether everything on screen is still loading; the feed then shows the spinner itself. */
    val fillScreen: Boolean by derivedStateOf {
        // The visible items change on every scrolled frame, so they are read only while something loads.
        if (loading.isEmpty()) return@derivedStateOf false
        val visible = visibleItemKeys()
        visible.isNotEmpty() && visible.all { it in loading }
    }

    // Picked among the visible ones: the list also composes messages just outside the screen.
    private val spinnerOwner: Any? by derivedStateOf {
        if (loading.isEmpty() || fillScreen) null else visibleItemKeys().firstOrNull { it in loading }
    }

    fun add(messageId: ChatMessageId) {
        if (messageId !in loading) loading.add(messageId)
    }

    fun remove(messageId: ChatMessageId) {
        loading.remove(messageId)
    }

    /** Whether [messageId] is the one message that shows a spinner in its own place. */
    fun showsSpinner(messageId: ChatMessageId): Boolean = spinnerOwner == messageId
}

val LocalChatLoadingMessages = staticCompositionLocalOf { ChatLoadingMessages() }
