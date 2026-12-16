package io.paritytech.polkadotapp.tools_media_connection_impl.nativeMedia

import android.app.Activity
import android.content.Intent
import android.webkit.WebView
import android.widget.FrameLayout
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class NativeMediaCompositorInstrumentedTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private lateinit var activity: Activity
    private lateinit var root: FrameLayout
    private lateinit var firstHost: FrameLayout
    private lateinit var secondHost: FrameLayout
    private lateinit var webView: WebView
    private lateinit var compositor: NativeMediaCompositor

    @Before
    fun setUp() {
        activity = instrumentation.startActivitySync(
            Intent(instrumentation.targetContext, MediaRegressionActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        )
        instrumentation.runOnMainSync {
            firstHost = FrameLayout(activity)
            secondHost = FrameLayout(activity)
            root = FrameLayout(activity).apply {
                addView(firstHost)
                addView(secondHost)
            }
            webView = WebView(activity)
            firstHost.addView(webView)
            activity.setContentView(root)
            compositor = NativeMediaCompositor({ error("No picture is drawn") }, {}, { _, _ -> null })
            compositor.attach(webView)
        }
        instrumentation.waitForIdleSync()
        assertEquals(3, firstHost.childCount)
    }

    @After
    fun tearDown() = instrumentation.runOnMainSync {
        compositor.close()
        webView.destroy()
        activity.finish()
    }

    @Test
    fun removingTheHostDetachesTheLayersWithoutBreakingTheParent() {
        instrumentation.runOnMainSync { root.removeView(firstHost) }
        instrumentation.waitForIdleSync()

        assertEquals(1, firstHost.childCount)
    }

    @Test
    fun movingThePageLeavesNoLayerInTheOldHost() {
        instrumentation.runOnMainSync {
            firstHost.removeView(webView)
            secondHost.addView(webView)
        }
        instrumentation.waitForIdleSync()

        assertEquals(listOf(0, 3), listOf(firstHost.childCount, secondHost.childCount))
    }
}
