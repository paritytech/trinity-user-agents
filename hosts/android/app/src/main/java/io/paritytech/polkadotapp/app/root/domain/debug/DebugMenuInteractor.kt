package io.paritytech.polkadotapp.app.root.domain.debug

import android.content.Context
import android.content.Intent
import dagger.hilt.android.qualifiers.ApplicationContext
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsResolver
import javax.inject.Inject
import kotlin.system.exitProcess

class DebugMenuInteractor @Inject constructor(
    @param:ApplicationContext private val context: Context,
    private val dotNsResolver: DotNsResolver,
) {
    suspend fun clearDotNsCacheAndRestart() {
        dotNsResolver.clearCache()

        context.packageManager.getLaunchIntentForPackage(context.packageName)
            ?.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK)
            ?.let(context::startActivity)

        exitProcess(0)
    }
}
