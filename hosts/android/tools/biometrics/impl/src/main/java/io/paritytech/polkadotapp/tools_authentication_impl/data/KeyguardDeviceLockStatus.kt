package io.paritytech.polkadotapp.tools_authentication_impl.data

import android.app.KeyguardManager
import android.content.Context
import io.paritytech.polkadotapp.common.presentation.resources.ContextManager
import io.paritytech.polkadotapp.tools_authentication_api.domain.DeviceLockStatus
import javax.inject.Inject

class KeyguardDeviceLockStatus @Inject constructor(
    private val contextManager: ContextManager,
) : DeviceLockStatus {
    override fun isDeviceSecure(): Boolean {
        val context = contextManager.applicationContext
        val keyguardManager = context.getSystemService(Context.KEYGUARD_SERVICE) as KeyguardManager
        return keyguardManager.isDeviceSecure
    }
}
