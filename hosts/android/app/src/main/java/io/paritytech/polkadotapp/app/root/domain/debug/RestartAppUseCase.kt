package io.paritytech.polkadotapp.app.root.domain.debug

import android.content.Context
import android.content.Intent
import dagger.hilt.android.qualifiers.ApplicationContext
import javax.inject.Inject
import kotlin.system.exitProcess

class RestartAppUseCase @Inject constructor(
    @param:ApplicationContext private val context: Context,
) {
    operator fun invoke() {
        context.packageManager.getLaunchIntentForPackage(context.packageName)
            ?.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK)
            ?.let(context::startActivity)

        exitProcess(0)
    }
}
