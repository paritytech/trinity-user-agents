package io.paritytech.polkadotapp.app.root.presentation.root.compose

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Rect
import android.os.SystemClock
import android.view.View
import android.view.ViewGroup
import android.view.ViewTreeObserver
import android.webkit.WebView
import androidx.annotation.ColorInt
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.statusBars
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import androidx.core.graphics.blue
import androidx.core.graphics.green
import androidx.core.graphics.red
import androidx.core.view.isVisible
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import kotlin.math.abs
import kotlin.math.max
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds

private val SAMPLE_DELAY = 200.milliseconds
private val SAMPLE_MAX_WAIT = 1.seconds
private const val SAMPLE_WIDTH = 40
private const val SAMPLE_HEIGHT = 8
private val MinimumBandHeight = 44.dp

private const val DARK_PAGE_LUMINANCE = 0.4f
private const val LIGHT_PAGE_LUMINANCE = 0.6f
private const val SAME_COLOUR_CHANNEL_DELTA = 0.05f
private const val RED_LUMINANCE_WEIGHT = 0.2126f
private const val GREEN_LUMINANCE_WEIGHT = 0.7152f
private const val BLUE_LUMINANCE_WEIGHT = 0.0722f

@Immutable
data class PageTone(val colour: Color, val dark: Boolean?)

@Composable
fun rememberPageTone(source: View): PageTone? {
    var tone by remember(source) { mutableStateOf<PageTone?>(null) }
    val behindPage = PolkadotTheme.colors.bg.surface.main.toArgb()
    val density = LocalDensity.current
    val bandHeight = max(WindowInsets.statusBars.getTop(density), with(density) { MinimumBandHeight.roundToPx() })

    DisposableEffect(source, behindPage, bandHeight) {
        val sampler = PageToneSampler(source, behindPage, bandHeight) { colour -> tone = nextPageTone(tone, colour) }
        sampler.start()
        onDispose { sampler.stop() }
    }

    return tone
}

internal fun nextPageTone(current: PageTone?, sampled: Color?): PageTone? {
    if (sampled == null) return null
    if (current != null && current.colour.isCloseTo(sampled)) return current

    val luminance = RED_LUMINANCE_WEIGHT * sampled.red + GREEN_LUMINANCE_WEIGHT * sampled.green + BLUE_LUMINANCE_WEIGHT * sampled.blue
    val dark = when {
        luminance < DARK_PAGE_LUMINANCE -> true
        luminance > LIGHT_PAGE_LUMINANCE -> false
        else -> current?.dark
    }
    return PageTone(sampled, dark)
}

private fun Color.isCloseTo(other: Color): Boolean =
    maxOf(abs(red - other.red), abs(green - other.green), abs(blue - other.blue)) < SAME_COLOUR_CHANNEL_DELTA

internal class PageToneSchedule(
    private val uptime: () -> Duration,
    private val post: (delay: Duration) -> Unit,
    private val cancel: () -> Unit,
) {
    private var waitingSince: Duration? = null
    private var lastSampleFoundPage = false

    fun onDraw(pageUnderBar: () -> Boolean) {
        if (lastSampleFoundPage || pageUnderBar()) request()
    }

    fun request() {
        val now = uptime()
        val since = waitingSince ?: now.also { waitingSince = it }
        if (now - since >= SAMPLE_MAX_WAIT) return
        cancel()
        post(SAMPLE_DELAY)
    }

    fun onSampled(foundPage: Boolean) {
        waitingSince = null
        lastSampleFoundPage = foundPage
    }
}

private class PageToneSampler(
    private val source: View,
    @ColorInt private val behindPage: Int,
    private val bandHeight: Int,
    private val onSample: (colour: Color?) -> Unit,
) : ViewTreeObserver.OnDrawListener {
    private val bitmap = Bitmap.createBitmap(SAMPLE_WIDTH, SAMPLE_HEIGHT, Bitmap.Config.ARGB_8888)
    private val canvas = Canvas(bitmap)
    private val pixels = IntArray(SAMPLE_WIDTH * SAMPLE_HEIGHT)

    private val sample: Runnable = Runnable {
        val colour = source.visibleWebView()?.let(::averageTopColour)
        schedule.onSampled(foundPage = colour != null)
        onSample(colour)
    }

    private val schedule = PageToneSchedule(
        uptime = { SystemClock.uptimeMillis().milliseconds },
        post = { delay -> source.postDelayed(sample, delay.inWholeMilliseconds) },
        cancel = { source.removeCallbacks(sample) },
    )

    fun start() {
        source.viewTreeObserver.addOnDrawListener(this)
        schedule.request()
    }

    fun stop() {
        source.viewTreeObserver.removeOnDrawListener(this)
        source.removeCallbacks(sample)
        bitmap.recycle()
    }

    override fun onDraw() = schedule.onDraw(pageUnderBar = { source.visibleWebView() != null })

    private fun averageTopColour(webView: WebView): Color {
        canvas.save()
        canvas.drawColor(behindPage)
        canvas.scale(SAMPLE_WIDTH.toFloat() / webView.width, SAMPLE_HEIGHT.toFloat() / bandHeight)
        canvas.translate(-webView.scrollX.toFloat(), -webView.scrollY.toFloat())
        webView.draw(canvas)
        canvas.restore()

        bitmap.getPixels(pixels, 0, SAMPLE_WIDTH, 0, 0, SAMPLE_WIDTH, SAMPLE_HEIGHT)
        var red = 0
        var green = 0
        var blue = 0
        pixels.forEach { pixel ->
            red += pixel.red
            green += pixel.green
            blue += pixel.blue
        }
        return Color(red = red / pixels.size, green = green / pixels.size, blue = blue / pixels.size)
    }
}

private fun View.visibleWebView(): WebView? {
    if (!isVisible || alpha == 0f) return null
    if (this is WebView) return takeIf { isUnderStatusBar() }
    if (this !is ViewGroup) return null
    for (index in childCount - 1 downTo 0) {
        getChildAt(index).visibleWebView()?.let { return it }
    }
    return null
}

private fun View.isUnderStatusBar(): Boolean {
    val location = IntArray(2).also(::getLocationInWindow)
    return location[1] == 0 && getGlobalVisibleRect(Rect())
}
