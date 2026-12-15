package io.paritytech.polkadotapp.app.telemetry

import io.paritytech.polkadotapp.common.data.telemetry.HostEventLevel
import io.sentry.SentryLevel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class HostBreadcrumbsTest {
    @Test
    fun `a marker is on the trail under its name, its level and its declared attributes`() {
        val crumb = hostBreadcrumb(
            marker = "truapi.chain.follow_budget_reached",
            level = HostEventLevel.WARNING,
            attributes = mapOf("held" to 8L, "money_moved" to true),
        )

        assertEquals(HostBreadcrumb.CATEGORY, crumb.category)
        assertEquals("truapi.chain.follow_budget_reached", crumb.message)
        assertEquals(SentryLevel.WARNING, crumb.level)
        assertEquals(mapOf("held" to 8L, "money_moved" to true), crumb.data)
    }

    @Test
    fun `an error marker is on the trail at error`() {
        val crumb = hostBreadcrumb("truapi.product_payment.request_failed", HostEventLevel.ERROR, emptyMap())

        assertEquals(SentryLevel.ERROR, crumb.level)
    }

    /**
     * The automatic sources stay off, and the gate is what holds if one is turned back on, so the
     * categories the SDK writes are named here.
     */
    @Test
    fun `only the markers this host writes go on the trail`() {
        assertTrue(HostBreadcrumb.admits(HostBreadcrumb.CATEGORY))
        assertFalse(HostBreadcrumb.admits("http"))
        assertFalse(HostBreadcrumb.admits("ui.lifecycle"))
        assertFalse(HostBreadcrumb.admits("navigation"))
        assertFalse(HostBreadcrumb.admits("device.event"))
        assertFalse(HostBreadcrumb.admits(null))
    }
}
