package io.paritytech.polkadotapp.feature_products_api.presentation.widget.materials

import android.graphics.Bitmap
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.rememberGraphicsLayer
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.IntSize
import io.parity.truapi.MaterialsResolution
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_products_api.model.JsWidget
import io.paritytech.polkadotapp.feature_products_api.presentation.widget.JsUiEventHandler
import io.paritytech.polkadotapp.feature_products_api.presentation.widget.JsWidgetRenderer
import io.paritytech.polkadotapp.feature_products_api.presentation.widget.LocalJsImageLoaded
import io.paritytech.polkadotapp.feature_products_api.presentation.widget.LocalJsMaterialsRenderer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.withContext
import timber.log.Timber
import kotlin.time.Duration.Companion.milliseconds

/**
 * Draws [face] with the shader layers [resolution] settles for its `Materials` nodes, held across faces by [materials].
 *
 * The layers read a picture of the face drawn plain over [plainBackground], which this keeps current as the face and its
 * images change. With no resolution, or while every node of it draws plain, the face draws as a plain [JsWidgetRenderer].
 * A face with more pixels than the largest material image is not pictured, and its nodes draw plain too.
 * [modifier] sizes the face, and the picture takes the same size.
 */
@Composable
fun MaterialsFace(
    modifier: Modifier = Modifier,
    face: JsWidget,
    resolution: MaterialsResolution?,
    materials: CardMaterialsSlot,
    jsEventHandler: JsUiEventHandler,
    plainBackground: @Composable BoxScope.() -> Unit = {},
) {
    if (resolution != null && materials.drawsMaterialsOf(resolution)) {
        LayeredFace(modifier, face, remember(resolution) { materials.of(resolution) }, jsEventHandler, plainBackground)
    } else {
        JsWidgetRenderer(widget = face, modifier = modifier, jsEventHandler = jsEventHandler)
    }
}

@Composable
private fun CardMaterialsSlot.drawsMaterialsOf(resolution: MaterialsResolution): Boolean {
    val resolved by resolution.resolved.collectAsState()
    return remember(resolved) { drawsMaterials(resolved) }
}

@Composable
private fun LayeredFace(
    modifier: Modifier,
    face: JsWidget,
    materials: CardMaterials,
    jsEventHandler: JsUiEventHandler,
    plainBackground: @Composable BoxScope.() -> Unit,
) {
    val plainFace = rememberGraphicsLayer()
    val captureRequests = remember { Channel<Unit>(Channel.CONFLATED) }
    val imageLoaded = remember<() -> Unit> { { captureRequests.trySend(Unit) } }
    val facePicture = remember { mutableStateOf<ImageBitmap?>(null) }
    val faceCoordinates = remember { mutableStateOf<LayoutCoordinates?>(null) }
    var tooLarge by remember { mutableStateOf(false) }

    DisposableEffect(materials) {
        materials.retain()
        onDispose { materials.release() }
    }

    // The copy asks for a picture when it redraws, which a new face does. An image loads into a layer of its
    // own that redraws without the copy, so it asks once it has loaded.
    LaunchedEffect(plainFace) {
        captureRequests.receiveAsFlow().collect {
            withFrameNanos { }
            val size = plainFace.size
            if (size.width == 0 || size.height == 0) return@collect
            val wasTooLarge = tooLarge
            tooLarge = size.tooLargeToCapture
            if (tooLarge) {
                if (!wasTooLarge) Timber.w("materials: a face of %s is too large to capture and draws plain", size)
                facePicture.value = null
                return@collect
            }
            val shown = facePicture.value?.asAndroidBitmap()
            val changed = runCancellableCatching {
                val captured = plainFace.toImageBitmap().asAndroidBitmap()
                withContext(Dispatchers.Default) {
                    captured.copy(Bitmap.Config.ARGB_8888, false)?.takeUnless { shown?.sameAs(it) == true }
                }
            }
                .logFailure("materials: the plain face was not captured")
                .getOrNull()
            if (changed != null) facePicture.value = changed.asImageBitmap()
            delay(BASE_CAPTURE_INTERVAL)
        }
    }

    Box {
        Box(
            modifier = Modifier
                .matchParentSize()
                .clearAndSetSemantics {}
                .focusProperties { canFocus = false }
                .onGloballyPositioned { faceCoordinates.value = it }
                .drawWithContent {
                    plainFace.record { this@drawWithContent.drawContent() }
                    captureRequests.trySend(Unit)
                }
        ) {
            CompositionLocalProvider(LocalJsImageLoaded provides imageLoaded) {
                plainBackground()
                JsWidgetRenderer(widget = face, modifier = Modifier.matchParentSize(), jsEventHandler = { _, _ -> })
            }
        }

        val layered = remember(materials) { CardMaterialsRenderer(materials, facePicture, faceCoordinates) }
        val plain = LocalJsMaterialsRenderer.current
        CompositionLocalProvider(LocalJsMaterialsRenderer provides if (tooLarge) plain else layered) {
            JsWidgetRenderer(widget = face, modifier = modifier, jsEventHandler = jsEventHandler)
        }
    }
}

internal val IntSize.tooLargeToCapture: Boolean get() = width.toLong() * height > MAX_CAPTURE_PIXELS

private val BASE_CAPTURE_INTERVAL = 250.milliseconds

// The pixels of the largest image the core lets a material read, 2048 a side, which is 16 MiB a copy.
private const val MAX_CAPTURE_PIXELS = 2048L * 2048L
