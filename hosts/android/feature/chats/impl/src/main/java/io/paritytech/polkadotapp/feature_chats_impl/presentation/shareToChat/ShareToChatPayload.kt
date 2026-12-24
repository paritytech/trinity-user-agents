package io.paritytech.polkadotapp.feature_chats_impl.presentation.shareToChat

import android.net.Uri
import android.os.Parcelable
import kotlinx.parcelize.Parcelize

@Parcelize
class ShareToChatPayload(
    val sessionId: String,
    val sources: List<Uri>,
    val declaredMimeType: String?,
) : Parcelable
