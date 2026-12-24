package io.paritytech.polkadotapp.feature_chats_impl.share

import android.content.Intent
import android.net.Uri
import androidx.core.content.IntentCompat
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ShareSessionId
import io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat.ShareToChatPayload
import javax.inject.Inject

class MediaShareReader @Inject constructor(
    private val ownContentAuthorities: OwnContentAuthorities,
) {
    fun canRead(intent: Intent): Boolean {
        return intent.action == Intent.ACTION_SEND || intent.action == Intent.ACTION_SEND_MULTIPLE
    }

    fun read(intent: Intent): ShareToChatPayload {
        return ShareToChatPayload(
            sessionId = ShareSessionId.new().value,
            sources = runCatching { intent.sharedStreams() }
                .logFailure("MediaShareReader.read")
                .getOrElse { emptyList() }
                .filter(ownContentAuthorities::isThirdPartyContent),
            declaredMimeType = intent.type,
        )
    }

    private fun Intent.sharedStreams(): List<Uri> {
        val streams = when (action) {
            Intent.ACTION_SEND_MULTIPLE -> IntentCompat.getParcelableArrayListExtra(this, Intent.EXTRA_STREAM, Uri::class.java)
                .orEmpty()
                .filterIsInstance<Uri>()

            else -> listOfNotNull(IntentCompat.getParcelableExtra(this, Intent.EXTRA_STREAM, Uri::class.java))
        }

        return streams.ifEmpty { clipDataUris() }.distinct()
    }

    private fun Intent.clipDataUris(): List<Uri> {
        val clip = clipData ?: return emptyList()
        return (0 until clip.itemCount).mapNotNull { clip.getItemAt(it).uri }
    }
}
