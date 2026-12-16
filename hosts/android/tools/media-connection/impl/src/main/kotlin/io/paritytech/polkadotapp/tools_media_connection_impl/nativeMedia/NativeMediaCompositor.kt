package io.paritytech.polkadotapp.tools_media_connection_impl.nativeMedia

import android.content.Context
import android.graphics.Outline
import android.graphics.Rect
import android.graphics.SurfaceTexture
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.TextureView
import android.view.View
import android.view.ViewGroup
import android.view.ViewOutlineProvider
import android.webkit.WebView
import android.widget.FrameLayout
import org.webrtc.EglBase
import org.webrtc.EglRenderer
import org.webrtc.GlRectDrawer
import org.webrtc.VideoFrame
import org.webrtc.VideoSink
import org.webrtc.VideoTrack
import uniffi.truapi.*
import java.util.concurrent.CountDownLatch
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

internal const val MAX_SURFACES = 12

/** Pictures are siblings of the WebView. WebView.draw/canvas/JS never traverse these layers. */
internal class NativeMediaCompositor(
    private val egl: () -> EglBase.Context,
    private val viewportChanged: (MediaViewport?) -> Unit,
    private val picture: (String, MediaPictureSource) -> VideoTrack?,
) : AutoCloseable {
    private val mainHandler = Handler(Looper.getMainLooper())
    private var webView: WebView? = null
    private var host: ViewGroup? = null
    private var below: FrameLayout? = null
    private var above: FrameLayout? = null
    private var revision = 0uL
    private var viewport: MediaViewport? = null
    private val layouts = mutableMapOf<String, Pair<ULong, List<MediaSurface>>>()
    private val pictures = mutableMapOf<Pair<String, UInt>, Picture>()
    private val layoutListener = View.OnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> changed() }
    private val attachListener = object : View.OnAttachStateChangeListener {
        override fun onViewAttachedToWindow(view: View) { attachLayers() }
        override fun onViewDetachedFromWindow(view: View) { detachLayers() }
    }

    fun attach(view: WebView) {
        close()
        webView = view
        view.addOnAttachStateChangeListener(attachListener)
        view.addOnLayoutChangeListener(layoutListener)
        if (view.isAttachedToWindow) attachLayers()
    }

    private fun attachLayers() {
        val view = webView ?: return
        val parent = view.parent as? FrameLayout ?: return
        if (host === parent) return
        host = parent
        below = FrameLayout(view.context).apply { isClickable = false; importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS }
        above = FrameLayout(view.context).apply { isClickable = false; importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS }
        parent.addView(below, parent.indexOfChild(view), FrameLayout.LayoutParams(-1, -1))
        parent.addView(above, parent.indexOfChild(view) + 1, FrameLayout.LayoutParams(-1, -1))
        changed()
    }

    private fun changed() {
        val view = webView ?: return
        val next = measure(view)
        if (next == viewport) return
        revision++
        clearPictures()
        layouts.clear()
        viewport = next?.copy(revision = revision)
        viewportChanged(viewport)
    }

    private fun measure(view: WebView): MediaViewport? {
        if (host == null || view.width <= 0 || view.height <= 0) return null
        @Suppress("DEPRECATION")
        val scale = view.scale.takeIf { it > 0f } ?: view.resources.displayMetrics.density
        return MediaViewport(revision, (view.width / scale).toUInt(), (view.height / scale).toUInt(), (scale * 1000).roundToInt().toUInt(), 1000u)
    }

    fun current(): MediaViewport? = viewport
    fun invalidateViewport() = changed()

    fun set(session: String, viewportRevision: ULong, layoutRevision: ULong, surfaces: List<MediaSurface>) {
        val current = viewport.orMediaFailure(HostMediaError.SurfaceUnavailable)
        requireMedia(viewportRevision == current.revision) { HostMediaError.StaleViewport(current.revision) }
        val previous = layouts[session]
        if (previous != null) {
            val (previousRevision, previousSurfaces) = previous
            requireMedia(layoutRevision >= previousRevision) { HostMediaError.StaleLayout(previousRevision) }
            if (layoutRevision == previousRevision) {
                requireMedia(sameSurfaces(surfaces, previousSurfaces)) { HostMediaError.InvalidSurface }
                return
            }
        }
        requireMedia(surfaces.size <= MAX_SURFACES && surfaces.distinctBy { it.surfaceId }.size == surfaces.size) {
            HostMediaError.InvalidSurface
        }
        requireMedia(surfaces.all { fitsScreen(it.rect) && fitsScreen(it.clip) }) { HostMediaError.InvalidSurface }
        layouts[session] = layoutRevision to surfaces.toList()
        refresh()
    }

    private fun fitsScreen(rect: MediaRect): Boolean =
        rect.width <= Int.MAX_VALUE.toUInt() && rect.height <= Int.MAX_VALUE.toUInt() &&
            rect.x.toLong() + rect.width.toLong() <= Int.MAX_VALUE &&
            rect.y.toLong() + rect.height.toLong() <= Int.MAX_VALUE

    private fun sameSurfaces(a: List<MediaSurface>, b: List<MediaSurface>): Boolean =
        a.size == b.size && a.indices.all { sameSurface(a[it], b[it]) }

    private fun sameSurface(a: MediaSurface, b: MediaSurface): Boolean {
        val sameSource = when (val source = a.source) {
            is MediaPictureSource.Local -> (b.source as? MediaPictureSource.Local)?.picture == source.picture
            is MediaPictureSource.Remote -> (b.source as? MediaPictureSource.Remote)?.let {
                it.picture == source.picture && it.participantId.contentEquals(source.participantId)
            } == true
        }
        return sameSource && a.surfaceId == b.surfaceId && a.rect == b.rect && a.clip == b.clip &&
            a.cornerRadius == b.cornerRadius && a.placement == b.placement && a.depth == b.depth &&
            a.fit == b.fit && a.mirrored == b.mirrored && a.visible == b.visible
    }

    /** One main-thread view-tree transaction. A picture that stays keeps its renderer, so it never goes blank. */
    fun refresh() {
        val view = webView ?: return
        val current = viewport ?: return
        val parent = host ?: return
        parent.suppressLayout(true)
        try {
            val shown = mutableSetOf<Pair<String, UInt>>()
            val density = current.deviceScaleNumerator.toFloat() / current.deviceScaleDenominator.toFloat()
            layouts.flatMap { (session, layout) -> layout.second.map { session to it } }
                .sortedWith(compareBy<Pair<String, MediaSurface>> { it.second.depth }.thenBy { it.first }.thenBy { it.second.surfaceId })
                .forEach { (session, surface) ->
                    if (!surface.visible || surface.rect.width == 0u || surface.rect.height == 0u) return@forEach
                    val track = picture(session, surface.source) ?: return@forEach
                    val layer = (if (surface.placement == MediaPlacement.BELOW_PRODUCT) below else above) ?: return@forEach
                    val left = (surface.rect.x * density).roundToInt()
                    val top = (surface.rect.y * density).roundToInt()
                    val width = (surface.rect.width.toLong() * density).roundToInt()
                    val height = (surface.rect.height.toLong() * density).roundToInt()
                    val clip = Rect(max(0, (surface.clip.x * density).roundToInt()), max(0, (surface.clip.y * density).roundToInt()),
                        min(view.width, ((surface.clip.x.toLong() + surface.clip.width.toLong()) * density).roundToInt()),
                        min(view.height, ((surface.clip.y.toLong() + surface.clip.height.toLong()) * density).roundToInt()))
                    if (!clip.intersect(left, top, left + width, top + height)) return@forEach
                    val key = session to surface.surfaceId
                    val contain = surface.fit == MediaFit.CONTAIN
                    val kept = pictures[key]?.takeIf { it.shows(track, surface.mirrored, contain, layer) }
                    val picture = kept ?: replace(key, Picture(layer, PictureView(view.context, egl(), track, surface.mirrored, contain)))
                    val container = picture.container
                    container.clipBounds = Rect(clip.left - left, clip.top - top, clip.right - left, clip.bottom - top)
                    container.outlineProvider = object : ViewOutlineProvider() {
                        override fun getOutline(v: View, outline: Outline) {
                            outline.setRoundRect(0, 0, width, height, min(surface.cornerRadius.toFloat() * density, min(width, height) / 2f))
                        }
                    }
                    container.layoutParams = FrameLayout.LayoutParams(width, height).apply { leftMargin = left; topMargin = top }
                    container.bringToFront()
                    shown.add(key)
                }
            (pictures.keys - shown).forEach { pictures.remove(it)?.close() }
        } finally {
            parent.suppressLayout(false)
        }
    }

    private fun replace(key: Pair<String, UInt>, picture: Picture): Picture {
        pictures.put(key, picture)?.close()
        return picture
    }

    fun remove(session: String) { layouts.remove(session); refresh() }
    private fun clearPictures() {
        pictures.values.forEach { it.close() }
        pictures.clear()
    }
    private fun detachLayers() {
        clearPictures()
        layouts.clear()
        removeWhenParentIsIdle(host, listOfNotNull(below, above))
        below = null; above = null; host = null
        revision++
        viewport = null
        viewportChanged(null)
    }

    // A parent that is detaching the WebView still walks its children, and crashes when one is removed meanwhile.
    private fun removeWhenParentIsIdle(parent: ViewGroup?, layers: List<View>) {
        if (parent == null) return
        mainHandler.post { layers.forEach(parent::removeView) }
    }

    override fun close() {
        webView?.removeOnAttachStateChangeListener(attachListener)
        webView?.removeOnLayoutChangeListener(layoutListener)
        detachLayers()
        webView = null
    }
}

private class Picture(private val layer: FrameLayout, private val view: PictureView) : AutoCloseable {
    val container = FrameLayout(view.context).apply {
        clipChildren = true
        clipToOutline = true
        addView(view, FrameLayout.LayoutParams(-1, -1, Gravity.CENTER))
    }

    init {
        layer.addView(container)
    }

    fun shows(track: VideoTrack, mirrored: Boolean, contain: Boolean, layer: FrameLayout) =
        view.track === track && view.mirrored == mirrored && view.contain == contain && this.layer === layer

    override fun close() {
        view.close()
        layer.removeView(container)
    }
}

private class PictureView(context: Context, egl: EglBase.Context, val track: VideoTrack, val mirrored: Boolean, val contain: Boolean) : TextureView(context), TextureView.SurfaceTextureListener, VideoSink, AutoCloseable {
    private val renderer = EglRenderer("trusted-media-picture")

    @Volatile private var closed = false

    @Volatile private var frameWidth = 0

    @Volatile private var frameHeight = 0
    init {
        isOpaque = false
        renderer.init(egl, EglBase.CONFIG_PLAIN, GlRectDrawer())
        renderer.setMirror(mirrored)
        surfaceTextureListener = this
        track.addSink(this)
    }
    override fun onFrame(frame: VideoFrame) {
        if (closed) return
        if (frame.rotatedWidth != frameWidth || frame.rotatedHeight != frameHeight) {
            frameWidth = frame.rotatedWidth; frameHeight = frame.rotatedHeight
            post { if (!closed) requestLayout() }
        }
        renderer.onFrame(frame)
    }
    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val width = MeasureSpec.getSize(widthMeasureSpec)
        val height = MeasureSpec.getSize(heightMeasureSpec)
        if (contain && frameWidth > 0 && frameHeight > 0) {
            val scale = min(width.toFloat() / frameWidth, height.toFloat() / frameHeight)
            setMeasuredDimension((frameWidth * scale).roundToInt(), (frameHeight * scale).roundToInt())
        } else setMeasuredDimension(width, height)
    }
    override fun onSurfaceTextureAvailable(surface: SurfaceTexture, width: Int, height: Int) { renderer.createEglSurface(surface); onSurfaceTextureSizeChanged(surface, width, height) }
    override fun onSurfaceTextureSizeChanged(surface: SurfaceTexture, width: Int, height: Int) { renderer.setLayoutAspectRatio(width.toFloat() / height.coerceAtLeast(1)) }
    override fun onSurfaceTextureUpdated(surface: SurfaceTexture) {}
    override fun onSurfaceTextureDestroyed(surface: SurfaceTexture): Boolean {
        if (closed) return true
        val released = CountDownLatch(1)
        renderer.releaseEglSurface { released.countDown() }
        released.await()
        return true
    }
    override fun close() {
        if (closed) return
        closed = true
        runCatching { track.removeSink(this) }
        runCatching { renderer.clearImage(0f, 0f, 0f, 0f) }
        runCatching { renderer.release() }
    }
}
