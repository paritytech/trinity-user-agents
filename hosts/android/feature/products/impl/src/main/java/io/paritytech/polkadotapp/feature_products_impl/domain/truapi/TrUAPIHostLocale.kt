package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import android.content.BroadcastReceiver
import android.content.ComponentCallbacks
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.res.Configuration
import androidx.core.content.ContextCompat
import dagger.hilt.android.qualifiers.ApplicationContext
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import uniffi.truapi.HostLocaleSubscribeItem
import java.time.ZoneId
import java.util.Locale
import javax.inject.Inject

class TrUAPIHostLocale @Inject constructor(
    @param:ApplicationContext private val context: Context,
) {
    fun current(): HostLocaleSubscribeItem {
        val locale = context.resources.configuration.locales[0] ?: Locale.getDefault()
        return HostLocaleSubscribeItem(locale.toLanguageTag(), ZoneId.systemDefault().id)
    }

    val updates = callbackFlow {
        val configuration = object : ComponentCallbacks {
            override fun onConfigurationChanged(newConfig: Configuration) {
                trySend(Unit)
            }

            override fun onLowMemory() = Unit
        }
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                trySend(Unit)
            }
        }
        ContextCompat.registerReceiver(
            context, receiver, IntentFilter(Intent.ACTION_TIMEZONE_CHANGED), ContextCompat.RECEIVER_NOT_EXPORTED,
        )
        context.registerComponentCallbacks(configuration)
        trySend(Unit)
        awaitClose {
            context.unregisterComponentCallbacks(configuration)
            context.unregisterReceiver(receiver)
        }
    }.conflate().map { current() }.distinctUntilChanged()
}
