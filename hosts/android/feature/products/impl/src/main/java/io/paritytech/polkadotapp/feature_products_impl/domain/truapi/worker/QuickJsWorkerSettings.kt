package io.paritytech.polkadotapp.feature_products_impl.domain.truapi.worker

import android.content.Context
import androidx.core.content.edit
import dagger.hilt.android.qualifiers.ApplicationContext
import io.paritytech.polkadotapp.common.utils.FeatureOption
import io.paritytech.polkadotapp.common.utils.isEnabled
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class QuickJsWorkerSettings @Inject constructor(
    @param:ApplicationContext context: Context,
) {
    private val prefs = context.getSharedPreferences("quickjs_workers", Context.MODE_PRIVATE)

    var enabled: Boolean
        get() = FeatureOption.DEBUG_MENU.isEnabled && prefs.getBoolean("enabled", false)
        set(value) = prefs.edit { putBoolean("enabled", value) }
}
