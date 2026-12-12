package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import android.util.Log
import io.paritytech.polkadotapp.common.data.telemetry.HostBreadcrumbRecorder
import io.paritytech.polkadotapp.common.data.telemetry.HostEventLevel
import io.paritytech.polkadotapp.common.data.telemetry.HostLogSink
import timber.log.Timber
import uniffi.truapi.CoreAttribute
import uniffi.truapi.CoreAttributeValue
import javax.inject.Inject

/**
 * Logs the core events both host bridges receive. Each event stays on the device as a debug line, and a
 * marker the core's table exports also goes to [HostLogSink] at the priority the table carries, and onto
 * the trail a later crash carries. The debug line stays below what `HostLogSinkTree` forwards, so an
 * exported event reaches Sentry once, with its attributes. A core line carrying free text goes on no
 * trail, since only a marker the table exports has attributes it declared.
 */
class CoreEventLogger @Inject constructor(
    private val sink: HostLogSink,
    private val breadcrumbs: HostBreadcrumbRecorder,
) {
    fun log(marker: String, attributes: List<CoreAttribute>) {
        val fields = attributes.joinToString(" ") { "${it.key}=${it.value.reported()}" }
        Timber.tag(CORE_TAG).d("%s: %s", marker, fields)
        val priority = CORE_MARKER_PRIORITIES[marker] ?: return
        val reported = attributes.associate { it.key to it.value.reported() }
        sink.log(priority, CORE_TAG, marker, reported)
        breadcrumbs.record(marker, priority.toHostEventLevel(), reported)
    }

    /** Only warn and error can be named in the table, so the priority it carries is one of the two. */
    private fun Int.toHostEventLevel() =
        if (this == Log.ERROR) HostEventLevel.ERROR else HostEventLevel.WARNING

    private fun CoreAttributeValue.reported(): Any = when (this) {
        is CoreAttributeValue.Text -> value
        is CoreAttributeValue.Count -> minOf(value, Long.MAX_VALUE.toULong()).toLong()
        is CoreAttributeValue.Flag -> value
    }

    private companion object {
        const val CORE_TAG = "truapi.core"
    }
}
