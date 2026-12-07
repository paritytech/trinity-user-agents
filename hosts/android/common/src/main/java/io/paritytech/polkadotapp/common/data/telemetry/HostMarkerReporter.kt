package io.paritytech.polkadotapp.common.data.telemetry

import io.paritytech.polkadotapp.common.utils.logFailure
import uniffi.truapi.CoreAttribute
import uniffi.truapi.CoreAttributeValue
import uniffi.truapi.CoreMarker
import uniffi.truapi.HostEventRecord
import uniffi.truapi.Severity
import javax.inject.Inject

/**
 * The core's marker table, asked about one signal.
 *
 * It answers with the name the signal carries, how loud it lands and which of
 * the offered attributes it declares, or with nothing when it keeps that
 * marker on the device.
 */
fun interface CoreMarkerTable {
    fun admit(marker: CoreMarker, attributes: List<CoreAttribute>): HostEventRecord?
}

/**
 * Reports a host signal through the core's marker table.
 *
 * The table decides the event's name, the level it lands at and which of the
 * offered attributes survive, so a caller chooses only which marker it raises
 * and what it knows about it.
 */
class HostMarkerReporter @Inject constructor(
    private val table: CoreMarkerTable,
    private val originProvider: HostEventOriginProvider,
    private val capture: HostEventCapture,
) {
    /** Offers [attributes], and this build of this app, to [marker]. */
    fun report(marker: CoreMarker, attributes: List<CoreAttribute>) {
        runCatching {
            capture.capture {
                table.admit(marker, originProvider.current().coreAttributes() + attributes)?.toHostEvent()
            }
        }.logFailure("Failed to report $marker")
    }
}

/**
 * This build of this app, in the keys the table's shared host origin group
 * declares. The launch id is the iOS host's alone, so nothing here offers one.
 */
fun HostEventOrigin.coreAttributes(): List<CoreAttribute> = buildList {
    add(CoreAttribute("host.platform", CoreAttributeValue.Text(platform)))
    add(CoreAttribute("host.app_variant", CoreAttributeValue.Text(appVariant)))
    add(CoreAttribute("host.app_flavor", CoreAttributeValue.Text(appFlavor)))
    add(CoreAttribute("host.native_app_version", CoreAttributeValue.Text(nativeAppVersion)))
    add(CoreAttribute("host.os_version", CoreAttributeValue.Text(osVersion)))
    if (appBuild >= 0) {
        add(CoreAttribute("host.app_build", CoreAttributeValue.Count(appBuild.toULong())))
    }
}

/**
 * The event a record the table built becomes.
 *
 * Nothing is added on the way through, not even the fields every other host
 * event shares, since the record already carries what the table declared. Text
 * is indexed and a number is not, so a signal is searched by the names it was
 * raised with.
 */
fun HostEventRecord.toHostEvent(): HostEvent {
    val tags = mutableMapOf<String, String>()
    val extras = mutableMapOf<String, Any>()

    attributes.forEach { attribute ->
        when (val value = attribute.value) {
            is CoreAttributeValue.Text -> tags[attribute.key] = value.value
            is CoreAttributeValue.Count -> extras[attribute.key] = value.value.asExtra()
            is CoreAttributeValue.Flag -> extras[attribute.key] = value.value
        }
    }

    return HostEvent(name = marker, level = severity.toHostEventLevel(), tags = tags, extras = extras)
}

private fun Severity.toHostEventLevel() = when (this) {
    Severity.WARN -> HostEventLevel.WARNING
    Severity.ERROR -> HostEventLevel.ERROR
}

/** Sentry reads a signed number, so a count past that range lands at the top of it rather than below zero. */
private fun ULong.asExtra(): Long = if (this > Long.MAX_VALUE.toULong()) Long.MAX_VALUE else toLong()
