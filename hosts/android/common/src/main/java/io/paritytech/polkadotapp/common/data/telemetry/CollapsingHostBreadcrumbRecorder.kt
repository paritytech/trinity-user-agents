package io.paritytech.polkadotapp.common.data.telemetry

/**
 * Keeps a marker raised in a loop from standing in for the whole trail.
 *
 * The trail holds the newest hundred markers, so a marker that repeats enough times evicts
 * everything raised before it and a crash arrives saying one thing over and over. A repeat
 * carrying the same attributes says nothing the place before it did not, so only the first of a
 * run takes a place and whatever came earlier survives.
 *
 * A marker whose attributes differ is a different occurrence and takes its own place, so two
 * chains failing in turn stay apart.
 */
class CollapsingHostBreadcrumbRecorder(
    private val wrapped: HostBreadcrumbRecorder,
) : HostBreadcrumbRecorder {
    private data class Occurrence(
        val marker: String,
        val level: HostEventLevel,
        val attributes: Map<String, Any>,
    )

    private val lock = Any()
    private var last: Occurrence? = null

    override fun record(marker: String, level: HostEventLevel, attributes: Map<String, Any>) {
        val occurrence = Occurrence(marker, level, attributes)
        val repeated = synchronized(lock) {
            (last == occurrence).also { last = occurrence }
        }

        if (repeated) return

        wrapped.record(marker, level, attributes)
    }
}
