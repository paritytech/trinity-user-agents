package io.paritytech.polkadotapp.common.data.telemetry

/**
 * Records one exported marker on the trail an issue carries.
 *
 * A crash arrives with a stack trace and nothing before it, and a trail is the
 * only thing the reporting backend attaches to one. Only a marker the core's
 * table exports reaches it, carrying the attributes that table declares, so a
 * trail says what the core and the host were doing without carrying anything a
 * provider, a product, a peer or an operating system wrote.
 */
fun interface HostBreadcrumbRecorder {
    /** Adds [marker] to the trail, under the level and the attributes the table declared for it. */
    fun record(marker: String, level: HostEventLevel, attributes: Map<String, Any>)
}
