package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import android.util.Log
import io.mockk.spyk
import io.mockk.verify
import org.junit.After
import org.junit.Before
import org.junit.Test
import timber.log.Timber

class CoreLogLineTest {
    private val tree = spyk(
        object : Timber.Tree() {
            public override fun log(priority: Int, tag: String?, message: String, t: Throwable?) = Unit
        },
    )

    @Before
    fun plant() {
        Timber.plant(tree)
    }

    @After
    fun uproot() {
        Timber.uprootAll()
    }

    /**
     * A local marker is logged below the level `HostLogSinkTree` forwards, whether its detail
     * describes what the person is doing, it only records that something went normally, or it is
     * free text a `tracing` call site wrote for whoever reads a device.
     */
    @Test
    fun `a local marker stays on the device`() {
        logCoreLine("truapi.native.callback.push_notification", "hello")
        logCoreLine("truapi.core.started", "truapi 0.0.0")
        logCoreLine("truapi.ws_bridge.connection_open", "one of eight")
        logCoreLine("truapi.tracing.warn", "truapi::runtime: retrying")

        verify(exactly = 1) {
            tree.log(Log.DEBUG, "truapi.core", "truapi.native.callback.push_notification: hello", null)
            tree.log(Log.DEBUG, "truapi.core", "truapi.core.started: truapi 0.0.0", null)
            tree.log(Log.DEBUG, "truapi.core", "truapi.ws_bridge.connection_open: one of eight", null)
            tree.log(Log.DEBUG, "truapi.core", "truapi.tracing.warn: truapi::runtime: retrying", null)
        }
        // Stated as its own negative, because a local line reaching info is the leak this test
        // exists to catch, a notification body and a record that something went normally alike.
        // `confirmVerified` cannot stand in for it: Timber calls `getExplicitTag`, the 3-arg `log`
        // and `getTag` on a planted tree before the call verified above, so acknowledging every
        // interaction is not something a Timber spy allows.
        verify(exactly = 0) {
            tree.log(Log.INFO, "truapi.core", "truapi.native.callback.push_notification: hello", null)
            tree.log(Log.INFO, "truapi.core", "truapi.core.started: truapi 0.0.0", null)
            tree.log(Log.INFO, "truapi.core", "truapi.ws_bridge.connection_open: one of eight", null)
            tree.log(Log.INFO, "truapi.core", "truapi.tracing.warn: truapi::runtime: retrying", null)
        }
    }

    /**
     * The severity comes from the core's table, so an error is alerted on separately rather than
     * arriving as one more info line.
     */
    @Test
    fun `an exported marker is logged at its own severity`() {
        logCoreLine("truapi.chain.follow_budget_reached", "four of four")
        logCoreLine("truapi.chain.call_failed", "kind=Unavailable seen=3")
        logCoreLine("truapi.wire.unknown_discriminant", "trait=7 method=2")

        verify(exactly = 1) {
            tree.log(Log.WARN, "truapi.core", "truapi.chain.follow_budget_reached: four of four", null)
            tree.log(Log.WARN, "truapi.core", "truapi.chain.call_failed: kind=Unavailable seen=3", null)
            tree.log(Log.ERROR, "truapi.core", "truapi.wire.unknown_discriminant: trait=7 method=2", null)
        }
        // The iOS twin gets this from comparing the whole recorded array. Here it is stated,
        // because a marker logged at its own level and at info as well would satisfy every
        // positive above while putting the severity decision back in two places.
        verify(exactly = 0) {
            tree.log(Log.INFO, "truapi.core", "truapi.wire.unknown_discriminant: trait=7 method=2", null)
        }
    }

    /**
     * Nothing downstream knows what an unlisted marker carries, so it is treated as local rather
     * than exported on the strength of its prefix.
     */
    @Test
    fun `a marker the table does not list stays on the device`() {
        logCoreLine("truapi.chain.not_registered", "whatever this is")

        verify(exactly = 1) {
            tree.log(Log.DEBUG, "truapi.core", "truapi.chain.not_registered: whatever this is", null)
        }
    }
}
