package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import androidx.core.content.ContextCompat
import dagger.hilt.android.qualifiers.ApplicationContext
import io.paritytech.polkadotapp.feature_settings_api.domain.language.AppLanguageProvider
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import uniffi.truapi.HostLocaleSubscribeItem
import java.time.ZoneId
import javax.inject.Inject

class TrUAPIHostLocale @Inject constructor(
    @param:ApplicationContext private val context: Context,
    private val language: AppLanguageProvider,
) {
    suspend fun current(): HostLocaleSubscribeItem = locale(language.languageTag.first())

    val updates = callbackFlow {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                trySend(Unit)
            }
        }
        ContextCompat.registerReceiver(
            context, receiver, IntentFilter(Intent.ACTION_TIMEZONE_CHANGED), ContextCompat.RECEIVER_NOT_EXPORTED,
        )
        trySend(Unit)
        awaitClose { context.unregisterReceiver(receiver) }
    }.combine(language.languageTag) { _, tag -> locale(tag) }.distinctUntilChanged()

    private fun locale(tag: String) = HostLocaleSubscribeItem(tag, ZoneId.systemDefault().id)
}
