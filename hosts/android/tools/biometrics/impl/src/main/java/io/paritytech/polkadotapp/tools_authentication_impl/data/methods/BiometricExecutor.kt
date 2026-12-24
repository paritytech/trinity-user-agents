package io.paritytech.polkadotapp.tools_authentication_impl.data.methods

import android.content.Intent
import androidx.activity.result.ActivityResult
import io.paritytech.polkadotapp.common.presentation.resources.ContextManager
import io.paritytech.polkadotapp.common.utils.ActivityResultExecutor
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.screenLockSettingsIntent
import io.paritytech.polkadotapp.tools_authentication_api.domain.AuthenticationFailedException
import io.paritytech.polkadotapp.tools_authentication_api.domain.DeviceLockStatus

class BiometricExecutor(
    contextManager: ContextManager,
    private val deviceLockStatus: DeviceLockStatus,
    coroutineDispatchers: CoroutineDispatchers,
) : ActivityResultExecutor<Unit>(contextManager, coroutineDispatchers) {
    override fun createIntent(): Intent = screenLockSettingsIntent()

    override fun handleResult(result: ActivityResult): Result<Unit> {
        return if (deviceLockStatus.isDeviceSecure()) {
            Result.success(Unit)
        } else {
            Result.failure(AuthenticationFailedException("Cannot use the app without device lock set"))
        }
    }
}
