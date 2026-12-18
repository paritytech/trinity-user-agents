package io.paritytech.polkadotapp.feature_usernames_impl.presentation.minimal.compose

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Dp
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.feature_usernames_impl.presentation.minimal.asDigitsText
import kotlinx.coroutines.delay
import kotlin.random.Random
import io.paritytech.polkadotapp.common.R as RCommon

private const val DIGITS_LENGTH = 2
private const val SPIN_MILLIS = 620f
private const val SPIN_STEP_MILLIS = 40f
private const val SELECT_AFTER_TAP_MILLIS = 30L
private const val QUIET_ALPHA = 0.3f

/**
 * The two digits after the dot. When a name lands they spin through random numbers, slowing down, and stop on theirs.
 *
 * Focusing selects both, so typing replaces them. The number is taken when the second digit goes in, on Done, or when
 * the field lets go; a field left as it was keeps the number it had.
 */
@Composable
internal fun NumberField(
    digits: Int,
    size: Dp,
    landings: Int,
    ink: Color,
    onDigitsEntered: (Int) -> Unit,
    modifier: Modifier = Modifier,
) {
    val focusManager = LocalFocusManager.current
    val style = nameTextStyle(size, ink)
    var editing by remember { mutableStateOf(false) }
    var face by remember { mutableStateOf<Int?>(null) }
    var value by remember { mutableStateOf(TextFieldValue(digits.asDigitsText())) }
    var before by remember { mutableStateOf<String?>(null) }
    var seenLanding by remember { mutableIntStateOf(landings) }
    if (landings != seenLanding) {
        seenLanding = landings
        // set here rather than in the effect, which starts a frame late and would flash the new number first
        if (!editing) face = Random.nextInt(1, 100)
    }

    if (!editing) {
        val shown = (face ?: digits).asDigitsText()
        if (value.text != shown) value = TextFieldValue(shown)
    }

    LaunchedEffect(landings) {
        if (landings == 0) return@LaunchedEffect
        if (editing) {
            // a name landed while the number was being typed: what was typed is dropped
            value = TextFieldValue(digits.asDigitsText(), TextRange(0, DIGITS_LENGTH))
            before = value.text
            return@LaunchedEffect
        }
        val start = withFrameMillis { it }
        var lastTurn = start
        while (true) {
            val now = withFrameMillis { it }
            val progress = (now - start) / SPIN_MILLIS
            if (progress >= 1f) break
            if (now - lastTurn > SPIN_STEP_MILLIS * (1 + 4 * progress * progress)) {
                face = Random.nextInt(1, 100)
                lastTurn = now
            }
        }
        face = null
    }

    LaunchedEffect(editing) {
        if (!editing) return@LaunchedEffect
        // after the tap that focused the field has placed its caret
        delay(SELECT_AFTER_TAP_MILLIS)
        value = value.copy(selection = TextRange(0, value.text.length))
    }

    val textMeasurer = rememberTextMeasurer()
    val density = LocalDensity.current
    val width = remember(style) {
        with(density) { ('0'..'9').maxOf { textMeasurer.measure("$it$it", style).size.width }.toDp() }
    }
    val label = stringResource(RCommon.string.minimal_onboarding_digits)

    Row(modifier = modifier, verticalAlignment = Alignment.CenterVertically) {
        NovaText(text = ".", style = style, color = ink.copy(alpha = QUIET_ALPHA))

        BasicTextField(
            value = value,
            onValueChange = { next ->
                val typed = next.text.filter(Char::isDigit).take(DIGITS_LENGTH)
                val retyped = typed != value.text
                value = TextFieldValue(typed, TextRange(minOf(next.selection.end, typed.length)))
                if (retyped && typed.length == DIGITS_LENGTH) focusManager.clearFocus()
            },
            textStyle = style.copy(color = if (editing) ink else ink.copy(alpha = QUIET_ALPHA)),
            cursorBrush = SolidColor(ink),
            singleLine = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Done),
            keyboardActions = KeyboardActions(onDone = { focusManager.clearFocus() }),
            modifier = Modifier
                .width(width)
                .semantics { contentDescription = label }
                .onFocusChanged { focus ->
                    when {
                        focus.isFocused && !editing -> {
                            editing = true
                            before = value.text
                        }

                        !focus.isFocused && editing -> {
                            editing = false
                            val entered = value.text.toIntOrNull()
                            if (value.text != before && entered != null) onDigitsEntered(entered)
                            before = null
                        }
                    }
                }
        )
    }
}
