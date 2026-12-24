package io.paritytech.polkadotapp.common.data.telemetry

import org.junit.Assert.assertEquals
import org.junit.Test

/** The trail holds a hundred places, so what a run of one marker costs is the whole question. */
class CollapsingHostBreadcrumbRecorderTest {
    private val crumbs = mutableListOf<Triple<String, HostEventLevel, Map<String, Any>>>()
    private val recorder = CollapsingHostBreadcrumbRecorder { marker, level, attributes ->
        crumbs += Triple(marker, level, attributes)
    }

    /**
     * A reconnect loop raises the same marker over and over, and a run of them would otherwise
     * leave room for nothing raised before it.
     */
    @Test
    fun `a marker raised in a loop takes one place on the trail`() {
        repeat(200) {
            recorder.record("truapi.chain.follow_interrupted", HostEventLevel.WARNING, mapOf("chain" to "c1"))
        }

        assertEquals(1, crumbs.size)
    }

    @Test
    fun `a marker raised again after another takes its own place`() {
        recorder.record("truapi.chain.follow_interrupted", HostEventLevel.WARNING, emptyMap())
        recorder.record("truapi.wire.unknown_discriminant", HostEventLevel.ERROR, emptyMap())
        recorder.record("truapi.chain.follow_interrupted", HostEventLevel.WARNING, emptyMap())

        assertEquals(
            listOf(
                "truapi.chain.follow_interrupted",
                "truapi.wire.unknown_discriminant",
                "truapi.chain.follow_interrupted",
            ),
            crumbs.map { it.first },
        )
    }

    /** Two chains failing in turn are two occurrences, so collapsing on the name alone loses one. */
    @Test
    fun `the same marker carrying different attributes is not a repeat`() {
        recorder.record("truapi.chain.follow_interrupted", HostEventLevel.WARNING, mapOf("chain" to "c1"))
        recorder.record("truapi.chain.follow_interrupted", HostEventLevel.WARNING, mapOf("chain" to "c2"))

        assertEquals(2, crumbs.size)
    }
}
