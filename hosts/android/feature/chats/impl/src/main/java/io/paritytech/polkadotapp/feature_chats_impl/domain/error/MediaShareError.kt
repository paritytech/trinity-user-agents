package io.paritytech.polkadotapp.feature_chats_impl.domain.error

sealed class MediaShareError(message: String) : Throwable(message) {
    data object NoAccount : MediaShareError("media was shared before an account was set up")

    data object NothingToShare : MediaShareError("the share carried no media")

    class Unknown(override val cause: Throwable) : MediaShareError("failed to open the shared media")
}

fun Throwable.asMediaShareError(): MediaShareError = this as? MediaShareError ?: MediaShareError.Unknown(this)
