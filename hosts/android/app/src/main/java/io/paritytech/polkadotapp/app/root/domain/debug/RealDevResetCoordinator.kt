package io.paritytech.polkadotapp.app.root.domain.debug

import android.app.ActivityManager
import android.content.Context
import dagger.hilt.android.qualifiers.ApplicationContext
import io.paritytech.polkadotapp.feature_splash_api.domain.DevResetCoordinator
import javax.inject.Inject

class RealDevResetCoordinator @Inject constructor(
    @param:ApplicationContext private val context: Context,
) : DevResetCoordinator {
    override suspend fun clearAllAndClose() {
        val activityManager = context.getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
        activityManager.clearApplicationUserData()
    }
}
