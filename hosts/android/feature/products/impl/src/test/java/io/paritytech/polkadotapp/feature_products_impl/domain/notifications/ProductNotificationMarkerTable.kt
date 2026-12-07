package io.paritytech.polkadotapp.feature_products_impl.domain.notifications

import io.paritytech.polkadotapp.common.data.telemetry.CoreMarkerTable
import uniffi.truapi.CoreAttribute
import uniffi.truapi.CoreMarker
import uniffi.truapi.HostEventRecord
import uniffi.truapi.Severity

/**
 * What the core's marker table declares for the two product notification markers.
 *
 * The table itself lives in the core and is reached over the native boundary, which a JVM test does not cross, so
 * its two entries are written out here field by field. An attribute whose key is not declared is dropped exactly as
 * the core drops one, so offering a key the table does not name fails the test that asserts the event.
 */
class ProductNotificationMarkerTable : CoreMarkerTable {
    override fun admit(marker: CoreMarker, attributes: List<CoreAttribute>): HostEventRecord? {
        val entry = ENTRIES[marker] ?: return null
        return HostEventRecord(
            marker = entry.name,
            severity = entry.severity,
            attributes = attributes.filter { it.key in entry.keys },
        )
    }

    private class Entry(val name: String, val severity: Severity, val keys: Set<String>)

    private companion object {
        val HOST_ORIGIN = setOf(
            "host.platform",
            "host.app_variant",
            "host.app_flavor",
            "host.native_app_version",
            "host.os_version",
            "host.launch_id",
            "host.app_build",
        )

        val ENTRIES = mapOf(
            CoreMarker.PRODUCT_NOTIFICATION_NOT_SCHEDULED to Entry(
                name = "truapi.product_notification.not_scheduled",
                severity = Severity.ERROR,
                keys = HOST_ORIGIN + setOf("product", "reason", "error_type", "notification_id"),
            ),
            CoreMarker.PRODUCT_NOTIFICATION_LIMIT_REACHED to Entry(
                name = "truapi.product_notification.limit_reached",
                severity = Severity.WARN,
                keys = HOST_ORIGIN + setOf("product", "booked"),
            ),
        )
    }
}
