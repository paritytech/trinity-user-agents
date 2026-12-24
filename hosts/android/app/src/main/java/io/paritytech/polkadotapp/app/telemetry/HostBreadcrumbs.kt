package io.paritytech.polkadotapp.app.telemetry

import io.paritytech.polkadotapp.common.data.telemetry.HostBreadcrumbRecorder
import io.paritytech.polkadotapp.common.data.telemetry.HostEventLevel
import io.sentry.Breadcrumb
import io.sentry.Sentry
import javax.inject.Inject

/** The fields every breadcrumb this host writes carries. */
object HostBreadcrumb {
    /**
     * The category of a breadcrumb built from an exported marker, and the only one the gate
     * admits, so a source turned on elsewhere is turned away there rather than trailing request
     * URLs and what the person touched.
     */
    const val CATEGORY = "truapi.marker"

    /**
     * Whether a breadcrumb carrying [category] goes on the trail. Only the one this host writes
     * does, so a source turned on elsewhere, which would carry request URLs and what the person
     * touched, trails nothing.
     */
    fun admits(category: String?): Boolean = category == CATEGORY
}

/**
 * Holds no state: the SDK owns the trail and keeps the newest of it that the options allow.
 *
 * A crash the core aborts on is read from the native scope, which the SDK writes on its own
 * executor, so the last marker before an abort can lose that race and the trail end one short.
 */
internal class SentryHostBreadcrumbRecorder @Inject constructor() : HostBreadcrumbRecorder {
    override fun record(marker: String, level: HostEventLevel, attributes: Map<String, Any>) {
        Sentry.addBreadcrumb(hostBreadcrumb(marker, level, attributes))
    }
}

/**
 * The one shape a breadcrumb this host writes takes, and so the one the gate in
 * [io.paritytech.polkadotapp.app.logging.SentryLogGate] admits. Its data carries the attributes
 * the marker's table entry declares and nothing else.
 */
internal fun hostBreadcrumb(
    marker: String,
    level: HostEventLevel,
    attributes: Map<String, Any>,
): Breadcrumb {
    val crumb = Breadcrumb()
    crumb.category = HostBreadcrumb.CATEGORY
    crumb.message = marker
    crumb.level = level.toSentryLevel()
    attributes.forEach { (key, value) -> crumb.setData(key, value) }
    return crumb
}
