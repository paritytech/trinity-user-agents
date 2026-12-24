package io.paritytech.polkadotapp.tools_push_notifications_impl.data

import io.novasama.substrate_sdk_android.extensions.toHexString
import io.paritytech.polkadotapp.common.data.os.OperatingSystem
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.tools_push_notifications_impl.BuildConfig
import io.paritytech.polkadotapp.tools_push_notifications_impl.data.network.api.NotifyApi
import io.paritytech.polkadotapp.tools_push_notifications_impl.data.network.models.NotifyRequest
import io.paritytech.polkadotapp.tools_push_notifications_impl.data.network.models.NotifyResponse
import javax.inject.Inject

class PushNotificationSender @Inject constructor(
    private val notifyApi: NotifyApi
) {
    suspend fun send(
        platformToken: String,
        operatingSystem: OperatingSystem,
        pushId: ByteArray,
        encryptedMessage: ByteArray,
        isVoIP: Boolean
    ): Result<Unit> = operatingSystem.toPlatformDto()
        .flatMap { platform ->
            runCancellableCatching {
                notifyApi.notify(
                    NotifyRequest(
                        deviceToken = platformToken,
                        pushId = pushId.toHexString(withPrefix = false),
                        bundlerId = BuildConfig.IOS_BUNDLE_ID,
                        platform = platform,
                        message = encryptedMessage.toHexString(withPrefix = false),
                        voip = isVoIP
                    )
                )
            }
        }
        .flatMap { response -> response.toResult() }

    private fun OperatingSystem.toPlatformDto(): Result<String> = when (this) {
        OperatingSystem.ANDROID -> Result.success("android")
        OperatingSystem.IOS -> Result.success("ios")
        OperatingSystem.UNKNOWN -> Result.failure(
            IllegalStateException("Operating system should be known to send a push notification")
        )
    }

    private fun NotifyResponse.toResult(): Result<Unit> = if (success) {
        Result.success(Unit)
    } else {
        Result.failure(IllegalStateException("Notify API returned unsuccessful response: $this"))
    }
}
