package io.paritytech.polkadotapp.common.data.telemetry

data class HostEventOrigin(
    val appVariant: String,
    val appFlavor: String,
    val nativeAppVersion: String,
    val platform: String,
    val osVersion: String,
    val appBuild: Long,
)

/**
 * The severity a host event carries, which the core's marker table declares.
 *
 * Both are captured as Sentry events. A signal with no severity can never be named in the table,
 * so it has no level and no route off the device.
 */
enum class HostEventLevel { WARNING, ERROR }

data class HostEvent(
    val name: String,
    val level: HostEventLevel,
    val tags: Map<String, String>,
    val extras: Map<String, Any>,
)

fun interface HostEventOriginProvider {
    fun current(): HostEventOrigin
}

/**
 * Captures a host event, unless host telemetry is off or [event] answers
 * nothing. A signal the core's marker table keeps on the device answers
 * nothing, and the event is built inside [event] so a capture that drops it
 * builds none.
 */
fun interface HostEventCapture {
    fun capture(event: () -> HostEvent?)
}
