package io.paritytech.polkadotapp.tools_media_connection_impl.nativeMedia

import android.app.Activity
import android.app.AlertDialog
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.media.projection.MediaProjectionManager
import android.os.Bundle
import android.os.IBinder
import androidx.core.app.NotificationManagerCompat
import dagger.hilt.android.qualifiers.ApplicationContext
import io.paritytech.polkadotapp.tools_media_connection_api.domain.nativeMedia.NativeMediaConsent
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import uniffi.truapi.HostMediaError
import java.lang.ref.WeakReference
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import javax.inject.Inject
import kotlin.time.Duration.Companion.seconds
import io.paritytech.polkadotapp.common.R as RCommon

private val SERVICE_START_DEADLINE = 10.seconds

/** Process-owned leases, never product addressable. No track or picker token crosses the JS boundary. */
internal object MediaServiceLeases {
    data class Lease(val product: String, val types: Int, val stop: () -> Unit, val stopScreen: () -> Unit)
    val leases = ConcurrentHashMap<String, Lease>()
    private class Waiting(val lease: Lease, val previous: Lease?) {
        val completion = CompletableDeferred<Unit>()
    }
    private val waiting = ConcurrentHashMap<String, Waiting>()

    // Leaves the service running while a start it has not handled yet is on its way.
    var stopIdleService: (() -> Unit)? = null

    suspend fun acquire(context: Context, id: String, lease: Lease) {
        val start = Waiting(lease, previous = leases.put(id, lease))
        waiting[id] = start
        try {
            context.startForegroundService(Intent(context, NativeMediaService::class.java))
            withTimeout(SERVICE_START_DEADLINE) { start.completion.await() }
        } catch (error: Throwable) {
            withdraw(id, start)
            if (leases.isEmpty()) stopIdleService?.invoke()
            // Android refuses a start from the background with an IllegalStateException, which cancellation also extends.
            throw if (error is IllegalStateException && error !is CancellationException) {
                MediaDomainFailure(HostMediaError.DeviceUnavailable)
            } else error
        } finally {
            waiting.remove(id, start)
        }
    }

    private fun withdraw(id: String, start: Waiting) {
        if (start.previous == null) leases.remove(id, start.lease) else leases.replace(id, start.lease, start.previous)
    }

    fun withdrawWaiting() { waiting.forEach(::withdraw) }

    fun release(context: Context, id: String) {
        if (leases.remove(id) == null) return
        if (leases.isEmpty()) stopIdleService?.invoke()
        else context.startService(Intent(context, NativeMediaService::class.java))
    }

    fun update(context: Context, id: String, types: Int) {
        val lease = leases[id] ?: return
        leases[id] = lease.copy(types = types)
        context.startService(Intent(context, NativeMediaService::class.java))
    }

    fun started() { waiting.values.forEach { it.completion.complete(Unit) } }
    fun failed(error: Throwable) { waiting.values.forEach { it.completion.completeExceptionally(error) } }
    fun stopped(ids: Set<String>) {
        ids.forEach { waiting[it]?.completion?.completeExceptionally(IllegalStateException("Media service unavailable")) }
        val current = ids.mapNotNull { leases.remove(it) }
        current.forEach { it.stop() }
    }
}

/** A receive-only call keeps this notification just as a sending/background call does. */
class NativeMediaService : Service() {
    private val adopted = mutableSetOf<String>()
    private var lastStartId = 0

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        MediaServiceLeases.stopIdleService = ::stopIdle
    }

    // Android kills the app when a service started for the foreground stops before it called startForeground,
    // so that call comes first even when every call has ended since.
    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        lastStartId = startId
        val refusal = runCatching { enterForeground(MediaServiceLeases.leases) }.exceptionOrNull()
        if (refusal != null) {
            // Only the calls that wait for this start asked for what Android refused. The others keep running.
            MediaServiceLeases.withdrawWaiting()
            val recovered = runCatching { enterForeground(MediaServiceLeases.leases) }.isSuccess
            if (!recovered) runCatching { enterForeground(emptyMap()) }
            MediaServiceLeases.failed(refusal)
            if (!recovered) {
                MediaServiceLeases.stopped(adopted)
                stopSelf(startId)
                return START_NOT_STICKY
            }
        }
        val leases = MediaServiceLeases.leases.toMap()
        if (leases.isEmpty()) {
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf(startId)
            return START_NOT_STICKY
        }
        MediaServiceLeases.started()
        when (intent?.action) {
            ACTION_END -> leases.values.forEach { it.stop() }
            ACTION_STOP_SCREEN -> leases.values.forEach { it.stopScreen() }
        }
        return START_NOT_STICKY
    }

    private fun enterForeground(leases: Map<String, MediaServiceLeases.Lease>) {
        adopted.addAll(leases.keys)
        val types = leases.values.fold(ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK) { value, lease -> value or lease.types }
        startForeground(NOTIFICATION_ID, NativeMediaNotification(this).create(leases.values.map { it.product }, types), types)
    }

    override fun onDestroy() {
        if (MediaServiceLeases.stopIdleService == ::stopIdle) MediaServiceLeases.stopIdleService = null
        MediaServiceLeases.stopped(adopted)
        super.onDestroy()
    }

    private fun stopIdle() = stopSelf(lastStartId)

    companion object {
        const val ACTION_END = "end"
        const val ACTION_STOP_SCREEN = "screen"
        private const val NOTIFICATION_ID = 47923

        fun indicatorAvailable(context: Context): Boolean {
            if (!NotificationManagerCompat.from(context).areNotificationsEnabled()) return false
            val channel = context.getSystemService(NotificationManager::class.java).getNotificationChannel(NativeMediaNotification.CHANNEL)
            return channel == null || channel.importance != NotificationManager.IMPORTANCE_NONE
        }
    }
}

internal class NativeMediaNotification(private val context: Context) {
    fun create(products: List<String>, serviceTypes: Int): Notification {
        val channel = NotificationChannel(CHANNEL, context.getString(RCommon.string.product_call_notification_channel), NotificationManager.IMPORTANCE_LOW)
        context.getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        val builder = Notification.Builder(context, CHANNEL)
            .setSmallIcon(android.R.drawable.ic_btn_speak_now)
            .setContentTitle(context.getString(RCommon.string.product_call_notification_title))
            .setContentText(products.distinct().joinToString())
            .setOngoing(true)
            .setContentIntent(openApp())
            .setDeleteIntent(command(NativeMediaService.ACTION_END))
            .setCategory(Notification.CATEGORY_CALL)
            .addAction(action(RCommon.string.product_call_notification_end, NativeMediaService.ACTION_END))
        if (serviceTypes and ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION != 0) {
            builder.addAction(action(RCommon.string.product_call_notification_stop_screen, NativeMediaService.ACTION_STOP_SCREEN))
        }
        return builder.build()
    }

    private fun action(labelRes: Int, name: String) =
        Notification.Action.Builder(null, context.getString(labelRes), command(name)).build()

    private fun command(name: String) = PendingIntent.getService(
        context,
        name.hashCode(),
        Intent(context, NativeMediaService::class.java).setAction(name),
        PENDING_INTENT_FLAGS,
    )

    private fun openApp(): PendingIntent? =
        context.packageManager.getLaunchIntentForPackage(context.packageName)
            ?.let { PendingIntent.getActivity(context, 0, it, PENDING_INTENT_FLAGS) }

    companion object {
        const val CHANNEL = "native-product-media"
        private const val PENDING_INTENT_FLAGS = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
    }
}

internal class RealNativeMediaConsent @Inject constructor(
    @param:ApplicationContext private val context: Context,
) : NativeMediaConsent {
    override suspend fun device(productId: String, permission: String): Boolean =
        NativeMediaPrompts.device(context, productId, permission)
}

internal object NativeMediaPrompts {
    data class Request(val title: String?, val message: String?, val permission: String?, val result: CompletableDeferred<Intent?>, var activity: WeakReference<Activity>? = null)
    val requests = ConcurrentHashMap<String, Request>()

    suspend fun screen(context: Context): Intent? = request(context, null, null)

    suspend fun device(context: Context, product: String, permission: String): Boolean {
        val (title, message) = if (permission == android.Manifest.permission.CAMERA) {
            RCommon.string.product_call_device_consent_camera_title to RCommon.string.product_call_device_consent_camera_message
        } else {
            RCommon.string.product_call_device_consent_microphone_title to RCommon.string.product_call_device_consent_microphone_message
        }
        return request(context, context.getString(title), context.getString(message, product))
            ?.getBooleanExtra("granted", false) ?: throw CancellationException()
    }

    suspend fun operatingSystemPermission(context: Context, permission: String) {
        if (context.checkSelfPermission(permission) == android.content.pm.PackageManager.PERMISSION_GRANTED) return
        val granted = request(context, null, null, permission)?.getBooleanExtra("granted", false)
            ?: throw CancellationException()
        if (!granted) throw SecurityException()
    }

    private suspend fun request(context: Context, title: String?, message: String?, permission: String? = null): Intent? = withContext(Dispatchers.Main.immediate) {
        val id = UUID.randomUUID().toString()
        val request = Request(title, message, permission, CompletableDeferred())
        requests[id] = request
        try {
            context.startActivity(Intent(context, NativeMediaConsentActivity::class.java)
                .putExtra("request", id).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            request.result.await()
        } finally {
            requests.remove(id)
            request.activity?.get()?.finish()
        }
    }
}

class NativeMediaConsentActivity : Activity() {
    private var requestId: String? = null
    private var request: NativeMediaPrompts.Request? = null
    private var dialog: AlertDialog? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        requestId = intent.getStringExtra("request")
        request = requestId?.let(NativeMediaPrompts.requests::get)
        val current = request ?: return finish()
        current.activity = WeakReference(this)
        if (current.permission != null) {
            if (checkSelfPermission(current.permission) == android.content.pm.PackageManager.PERMISSION_GRANTED) {
                current.result.complete(Intent().putExtra("granted", true))
                finish()
            } else if (savedInstanceState == null) requestPermissions(arrayOf(current.permission), 2)
        } else if (current.title == null) {
            if (savedInstanceState == null) {
                startActivityForResult(getSystemService(MediaProjectionManager::class.java).createScreenCaptureIntent(), 1)
            }
        } else {
            dialog = AlertDialog.Builder(this).setTitle(current.title).setMessage(current.message)
                .setPositiveButton(RCommon.string.product_call_consent_allow) { _, _ ->
                    current.result.complete(Intent().putExtra("granted", true))
                    finish()
                }
                .setNegativeButton(RCommon.string.product_call_consent_deny) { _, _ -> current.result.complete(Intent().putExtra("granted", false)); finish() }
                .setOnCancelListener { current.result.completeExceptionally(CancellationException()); finish() }.show()
        }
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == 1) {
            request?.result?.complete(data.takeIf { resultCode == RESULT_OK })
            finish()
        }
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode == 2) {
            if (grantResults.isEmpty()) request?.result?.completeExceptionally(CancellationException())
            else request?.result?.complete(Intent().putExtra("granted", grantResults.all { it == android.content.pm.PackageManager.PERMISSION_GRANTED }))
            finish()
        }
    }

    override fun onDestroy() {
        dialog?.dismiss()
        if (!isChangingConfigurations) request?.result?.completeExceptionally(CancellationException())
        super.onDestroy()
    }
}
