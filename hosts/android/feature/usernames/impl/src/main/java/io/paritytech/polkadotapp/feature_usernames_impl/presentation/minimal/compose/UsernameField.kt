package io.paritytech.polkadotapp.feature_usernames_impl.presentation.minimal.compose

import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxWidth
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
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.OffsetMapping
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import io.paritytech.polkadotapp.feature_usernames_impl.R
import io.paritytech.polkadotapp.feature_usernames_impl.presentation.minimal.UsernameSuggestions
import kotlin.math.floor
import io.paritytech.polkadotapp.common.R as RCommon

internal val NameFullSize = 64.dp
internal const val NAME_LINE_HEIGHT = 1.03125f
internal val NameMinimumSize = 24.dp
private val NameFontFamily = FontFamily(Font(R.font.unbounded_black, FontWeight.Black))
private const val SETTLE_MILLIS = 420f
private val Alphabet = ('a'..'z').toList()

@Composable
internal fun nameTextStyle(size: Dp, color: Color): TextStyle {
    val fontSize = with(LocalDensity.current) { size.toSp() }
    return TextStyle(
        fontFamily = NameFontFamily,
        fontWeight = FontWeight.Black,
        fontSize = fontSize,
        lineHeight = fontSize * NAME_LINE_HEIGHT,
        letterSpacing = (-0.03).em,
        color = color,
        lineHeightStyle = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None)
    )
}

/**
 * The name, typed in place at [size]. Up to ten letters it is one line; a longer one goes onto two, breaking
 * where [UsernameSuggestions.lineBreak] says, and shrinks only when a line is still too wide. The break is shown
 * between the letters and never becomes part of the name, so the caret keeps its letter across it.
 *
 * A name that lands from the dice or a suggestion settles into place: its letters run through random ones and lock
 * left to right, each stand-in no wider than the letter it stands for, so the name keeps its size and its lines.
 */
@Composable
internal fun UsernameField(
    name: String,
    size: Dp,
    landings: Int,
    ink: Color,
    focusRequester: FocusRequester,
    onNameChanged: (String) -> Unit,
    onDone: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val textMeasurer = rememberTextMeasurer()
    val density = LocalDensity.current
    val fullStyle = nameTextStyle(size, ink)
    val measuringStyle = nameTextStyle(NameFullSize, Color.Unspecified)
    val letterWidths = remember(measuringStyle) {
        Alphabet.associateWith { textMeasurer.measure(it.toString(), measuringStyle).size.width }
    }

    var value by remember { mutableStateOf(TextFieldValue(name, TextRange(name.length))) }
    var face by remember { mutableStateOf<String?>(null) }
    var seenLanding by remember { mutableIntStateOf(landings) }
    if (landings != seenLanding) {
        seenLanding = landings
        value = TextFieldValue(name, TextRange(name.length))
        // set here rather than in the effect, which starts a frame late and would flash the new name first
        face = scrambled(name, settled = 0, letterWidths = letterWidths)
    }

    BoxWithConstraints(modifier.fillMaxWidth()) {
        val text = value.text
        val split = UsernameSuggestions.lineBreak(text)
        val fittedSize = remember(text, maxWidth, fullStyle) {
            val widest = lines(text, split).maxOf { line ->
                textMeasurer.measure(line, fullStyle, softWrap = false).size.width
            }
            val room = with(density) { (maxWidth - 2.dp).toPx() }
            if (widest <= room) {
                size
            } else {
                val scaled = floor(room / widest * size.value * 10) / 10
                maxOf(NameMinimumSize, scaled.dp)
            }
        }
        val style = nameTextStyle(fittedSize, ink)

        LaunchedEffect(landings) {
            if (landings != 0 && text.isNotEmpty()) {
                val start = withFrameMillis { it }
                while (value.text == text) {
                    val progress = (withFrameMillis { it } - start) / SETTLE_MILLIS
                    if (progress >= 1f) break
                    face = scrambled(text, settled = (progress * text.length).toInt(), letterWidths = letterWidths)
                }
            }
            face = null
        }

        val label = stringResource(RCommon.string.minimal_onboarding_username)
        BasicTextField(
            value = value,
            onValueChange = { next ->
                if ('\n' in next.text) {
                    onDone()
                    return@BasicTextField
                }
                val cleaned = UsernameSuggestions.clean(next.text)
                face = null
                value = if (cleaned == next.text) next else TextFieldValue(cleaned, TextRange(cleaned.length))
                if (cleaned != text) onNameChanged(cleaned)
            },
            textStyle = style,
            cursorBrush = SolidColor(ink),
            visualTransformation = NameTransformation(split, face),
            keyboardOptions = KeyboardOptions(
                capitalization = KeyboardCapitalization.None,
                autoCorrectEnabled = false,
                keyboardType = KeyboardType.Ascii,
                imeAction = ImeAction.Done
            ),
            keyboardActions = KeyboardActions(onDone = { onDone() }),
            modifier = Modifier
                .fillMaxWidth()
                .focusRequester(focusRequester)
                .semantics { contentDescription = label }
        )
    }
}

/** Each letter from [settled] on is swapped for a random one no wider than it, so the name keeps its width. */
private fun scrambled(name: String, settled: Int, letterWidths: Map<Char, Int>): String =
    name.mapIndexed { index, letter ->
        val width = letterWidths[letter]
        if (index < settled || width == null) {
            letter
        } else {
            Alphabet.filter { letterWidths.getValue(it) <= width }.random()
        }
    }.joinToString("")

private fun lines(name: String, split: Int?): List<String> =
    if (split == null) listOf(name) else listOf(name.take(split), name.drop(split))

/** Shows [face] in place of the name while it settles, and a line break at [split] that is not part of the name. */
private data class NameTransformation(val split: Int?, val face: String?) : VisualTransformation {
    override fun filter(text: AnnotatedString): TransformedText {
        val letters = face?.takeIf { it.length == text.length } ?: text.text
        if (split == null || split >= letters.length) {
            return TransformedText(AnnotatedString(letters), OffsetMapping.Identity)
        }
        val shown = letters.take(split) + "\n" + letters.drop(split)
        return TransformedText(
            AnnotatedString(shown),
            object : OffsetMapping {
                override fun originalToTransformed(offset: Int) = if (offset > split) offset + 1 else offset
                override fun transformedToOriginal(offset: Int) = if (offset > split) offset - 1 else offset
            }
        )
    }
}
