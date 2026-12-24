package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import android.util.Log
import io.mockk.mockk
import io.mockk.spyk
import io.mockk.verify
import io.paritytech.polkadotapp.common.data.telemetry.HostEventLevel
import io.paritytech.polkadotapp.common.data.telemetry.HostLogSink
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import timber.log.Timber
import uniffi.truapi.CoreAttribute
import uniffi.truapi.CoreAttributeValue

class CoreEventLoggerTest {
    private val tree = spyk(
        object : Timber.Tree() {
            public override fun log(priority: Int, tag: String?, message: String, t: Throwable?) = Unit
        },
    )
    private val sink = mockk<HostLogSink>(relaxed = true)
    private val crumbs = mutableListOf<Triple<String, HostEventLevel, Map<String, Any>>>()
    private val logger = CoreEventLogger(sink) { marker, level, attributes ->
        crumbs += Triple(marker, level, attributes)
    }
    private val attributes = listOf(
        CoreAttribute("outcome", CoreAttributeValue.Text("sent")),
        CoreAttribute("age_ms", CoreAttributeValue.Count(1200uL)),
        CoreAttribute("money_moved", CoreAttributeValue.Flag(true)),
    )

    @Before
    fun plant() {
        Timber.plant(tree)
    }

    @After
    fun uproot() {
        Timber.uprootAll()
    }

    @Test
    fun `an exported marker reaches the sink with its attributes`() {
        logger.log("truapi.chain.follow_budget_reached", attributes)

        verify(exactly = 1) {
            sink.log(
                Log.WARN,
                "truapi.core",
                "truapi.chain.follow_budget_reached",
                mapOf("outcome" to "sent", "age_ms" to 1200L, "money_moved" to true),
            )
        }
        verify(exactly = 1) {
            tree.log(
                Log.DEBUG,
                "truapi.core",
                "truapi.chain.follow_budget_reached: outcome=sent age_ms=1200 money_moved=true",
                null,
            )
        }
    }

    @Test
    fun `a local marker stays on the device`() {
        logger.log("truapi.native.callback.push_notification", attributes)

        verify(exactly = 0) { sink.log(any(), any(), any(), any()) }
        assertTrue(crumbs.isEmpty())
    }

    @Test
    fun `a marker the table does not list stays on the device`() {
        logger.log("truapi.chain.not_registered", attributes)

        verify(exactly = 0) { sink.log(any(), any(), any(), any()) }
        assertTrue(crumbs.isEmpty())
    }

    @Test
    fun `an exported marker goes on the trail with its attributes`() {
        logger.log("truapi.chain.follow_budget_reached", attributes)

        assertEquals(
            listOf(
                Triple(
                    "truapi.chain.follow_budget_reached",
                    HostEventLevel.WARNING,
                    mapOf("outcome" to "sent", "age_ms" to 1200L, "money_moved" to true),
                ),
            ),
            crumbs,
        )
    }

    @Test
    fun `a marker the table exports at error goes on the trail at error`() {
        logger.log("truapi.wire.unknown_discriminant", attributes)

        assertEquals(listOf(HostEventLevel.ERROR), crumbs.map { it.second })
    }
}
