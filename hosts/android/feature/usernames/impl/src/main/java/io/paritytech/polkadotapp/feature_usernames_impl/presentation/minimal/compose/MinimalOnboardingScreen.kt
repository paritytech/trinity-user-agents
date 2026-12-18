package io.paritytech.polkadotapp.feature_usernames_impl.presentation.minimal.compose

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.paritytech.polkadotapp.design.components.icon.NovaIcon
import io.paritytech.polkadotapp.design.components.progress.NovaCircularProgressIndicator
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.design.components.themeLine.PolkadotThemeLine
import io.paritytech.polkadotapp.design.components.themeLine.ThemeLineLabels
import io.paritytech.polkadotapp.design.components.themeLine.ThemeLineState
import io.paritytech.polkadotapp.design.components.themeLine.rememberThemeLineState
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.designsystem.typography.PolkadotFontFamilies
import io.paritytech.polkadotapp.feature_usernames_api.presentation.MIN_USERNAME_LENGTH
import io.paritytech.polkadotapp.feature_usernames_impl.presentation.minimal.HintTone
import io.paritytech.polkadotapp.feature_usernames_impl.presentation.minimal.MinimalOnboardingState
import io.paritytech.polkadotapp.feature_usernames_impl.presentation.minimal.MinimalOnboardingViewModel
import io.paritytech.polkadotapp.feature_usernames_impl.presentation.minimal.NameHint
import kotlinx.collections.immutable.ImmutableList
import kotlinx.coroutines.delay
import kotlin.math.roundToInt
import io.paritytech.polkadotapp.common.R as RCommon

private val Edge = 24.dp
private val HeaderClearance = 16.dp
private val HintGap = 12.dp
private val HintHeight = 18.dp
private val HintRoom = HintGap + HintHeight + 8.dp
private val SuggestionBarHeight = 44.dp
private val RerollWidth = 44.dp
private val RerollIconSize = 28.dp
private val RerollEasing = CubicBezierEasing(0.2f, 0.9f, 0.25f, 1.25f)
private const val KEYBOARD_DELAY_MILLIS = 450L
private const val THEME_GLIDE_MILLIS = 280
private const val DRAG_GLIDE_MILLIS = 80

private class MinimalColors(val paper: Color, val ink: Color)

@Composable
fun MinimalOnboardingScreen(viewModel: MinimalOnboardingViewModel) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    val lineState = rememberThemeLineState(viewModel.initialTheme, viewModel::onThemeSettled)

    PolkadotTheme(theme = lineState.theme) {
        MinimalOnboardingContent(
            state = state,
            lineState = lineState,
            onNameChanged = viewModel::onNameChanged,
            onDigitsEntered = viewModel::onDigitsEntered,
            onReroll = viewModel::onReroll,
            onSuggestionPicked = viewModel::onSuggestionPicked,
            onContinue = viewModel::onContinue,
            onRecover = viewModel::onRecover,
            onTermsClicked = viewModel::onTermsClicked,
            onPrivacyPolicyClicked = viewModel::onPrivacyPolicyClicked
        )
    }
}

/**
 * The screen opens with the keyboard up, the generated name in the field and the caret at its end. The screen does
 * not move for it: the theme line and Continue wait under the keys until it goes down. Only on a screen too short for
 * the hint to clear the keys do the question and the name rise, by as much as that takes; where rising as far as the
 * header is still not enough, the name and its number shrink until the hint clears the keys.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun MinimalOnboardingContent(
    state: MinimalOnboardingState,
    lineState: ThemeLineState,
    onNameChanged: (String) -> Unit,
    onDigitsEntered: (Int) -> Unit,
    onReroll: () -> Unit,
    onSuggestionPicked: (String) -> Unit,
    onContinue: () -> Unit,
    onRecover: () -> Unit,
    onTermsClicked: () -> Unit,
    onPrivacyPolicyClicked: () -> Unit,
) {
    val glide = tween<Color>(if (lineState.isDragging) DRAG_GLIDE_MILLIS else THEME_GLIDE_MILLIS)
    val paper by animateColorAsState(PolkadotTheme.colors.bg.surface.main, glide, label = "paper")
    val ink by animateColorAsState(PolkadotTheme.colors.bg.surface.containerInverted, glide, label = "ink")
    val colors = MinimalColors(paper, ink)

    val density = LocalDensity.current
    val keyboard = LocalSoftwareKeyboardController.current
    val haptics = LocalHapticFeedback.current
    val nameFocus = remember { FocusRequester() }
    val focusManager = LocalFocusManager.current

    var screenBottom by remember { mutableFloatStateOf(0f) }
    var headerBottom by remember { mutableFloatStateOf(0f) }
    var nameTop by remember { mutableFloatStateOf(0f) }
    var nameBottom by remember { mutableFloatStateOf(0f) }
    var titleHeight by remember { mutableFloatStateOf(0f) }
    val textMeasurer = rememberTextMeasurer()
    val fullNameStyle = nameTextStyle(NameFullSize, Color.Unspecified)
    val fullName = remember(fullNameStyle) {
        NameHeights(
            oneLine = textMeasurer.measure("0", fullNameStyle).size.height.toFloat(),
            twoLines = textMeasurer.measure("a\na", fullNameStyle).size.height.toFloat()
        )
    }

    val imeBottom = WindowInsets.ime.getBottom(density)
    val lift = with(density) {
        if (imeBottom == 0) {
            0f
        } else {
            val keyboardTop = screenBottom - imeBottom - SuggestionBarHeight.toPx()
            val needed = nameBottom + HintRoom.toPx() - keyboardTop
            val room = nameTop - headerBottom - HeaderClearance.toPx()
            needed.coerceAtMost(room).coerceAtLeast(0f)
        }
    }
    val nameSize = with(density) {
        if (imeBottom == 0) {
            NameFullSize
        } else {
            val keyboardTop = screenBottom - imeBottom - SuggestionBarHeight.toPx()
            val room = keyboardTop - HintRoom.toPx() - headerBottom - HeaderClearance.toPx() - titleHeight
            nameSizeFitting(room, fullName)
        }
    }

    // back from the backup screens with a wallet, the screen opens already creating the account
    val creating by rememberUpdatedState(state.isCreating)
    LaunchedEffect(Unit) {
        delay(KEYBOARD_DELAY_MILLIS)
        if (!creating) {
            nameFocus.requestFocus()
            keyboard?.show()
        }
    }

    LaunchedEffect(state.isCreating) {
        if (state.isCreating) {
            focusManager.clearFocus()
            keyboard?.hide()
        }
    }

    LaunchedEffect(state.landings) {
        if (state.landings > 0) haptics.performHapticFeedback(HapticFeedbackType.SegmentTick)
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(paper)
            .onGloballyPositioned { screenBottom = it.boundsInWindow().bottom }
            .pointerInput(Unit) { detectTapGestures { focusManager.clearFocus() } }
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .systemBarsPadding()
                .padding(horizontal = Edge)
                .padding(bottom = 8.dp)
        ) {
            Header(
                ink = ink,
                onRecover = onRecover,
                modifier = Modifier.onGloballyPositioned { headerBottom = it.boundsInWindow().bottom }
            )

            Gap(weight = 3)

            Column(
                modifier = Modifier
                    // read before the offset, which moves only the drawing: this is where they sit unlifted
                    .onGloballyPositioned {
                        val bounds = it.boundsInWindow()
                        nameTop = bounds.top
                        nameBottom = bounds.bottom
                    }
                    .offset { IntOffset(0, -lift.roundToInt()) }
            ) {
                NovaText(
                    text = stringResource(RCommon.string.minimal_onboarding_title),
                    style = interStyle(22.dp, FontWeight.Medium),
                    color = ink.copy(alpha = 0.6f),
                    modifier = Modifier
                        .onSizeChanged { titleHeight = it.height.toFloat() }
                        .padding(bottom = 20.dp)
                )

                NameBlock(
                    state = state,
                    nameSize = nameSize,
                    colors = colors,
                    night = lineState.night,
                    nameFocus = nameFocus,
                    onNameChanged = onNameChanged,
                    onDigitsEntered = onDigitsEntered,
                    onReroll = onReroll,
                    onDone = { focusManager.clearFocus() }
                )
            }

            Gap(weight = 4)

            PolkadotThemeLine(
                state = lineState,
                labels = ThemeLineLabels(
                    colour = stringResource(RCommon.string.settings_theme_line_colour),
                    light = stringResource(RCommon.string.settings_theme_line_light),
                    dark = stringResource(RCommon.string.settings_theme_line_dark)
                )
            )

            Footer(
                colors = colors,
                canContinue = state.canContinue,
                creating = state.isCreating,
                onContinue = onContinue,
                onTermsClicked = onTermsClicked,
                onPrivacyPolicyClicked = onPrivacyPolicyClicked
            )
        }

        if (WindowInsets.isImeVisible) {
            SuggestionBar(
                names = state.suggestions,
                ink = ink,
                background = PolkadotTheme.colors.bg.surface.nested,
                onPick = onSuggestionPicked,
                modifier = Modifier
                    .align(Alignment.BottomCenter)
                    .windowInsetsPadding(WindowInsets.ime)
            )
        }

        if (state.isCreating) {
            Box(
                Modifier
                    .fillMaxSize()
                    .pointerInput(Unit) { awaitEachGesture { awaitFirstDown().consume() } }
            )
        }
    }
}

/** The space above and below the name, in the frames' proportions (3 : 4), never quite closing. */
@Composable
private fun ColumnScope.Gap(weight: Int) {
    Box(
        Modifier
            .weight(weight.toFloat())
            .heightIn(min = 4.dp * weight)
    )
}

@Composable
private fun Header(ink: Color, onRecover: () -> Unit, modifier: Modifier = Modifier) {
    Row(
        modifier = modifier
            .fillMaxWidth()
            // the root already insets every screen by the 20 dp chain health row, which lowers it as far as iOS
            .padding(top = 12.dp),
        verticalAlignment = Alignment.Top
    ) {
        NovaIcon(
            imageVector = PolkadotLogo,
            contentDescription = null,
            tint = ink,
            modifier = Modifier.size(width = 103.dp, height = 24.dp)
        )

        Box(Modifier.weight(1f))

        Column(
            horizontalAlignment = Alignment.End,
            modifier = Modifier.clickable(
                interactionSource = remember { MutableInteractionSource() },
                indication = null,
                role = Role.Button,
                onClick = onRecover
            )
        ) {
            NovaText(
                text = stringResource(RCommon.string.minimal_onboarding_had_account),
                style = interStyle(12.dp, FontWeight.Medium),
                color = ink.copy(alpha = 0.6f)
            )
            NovaText(
                text = stringResource(RCommon.string.minimal_onboarding_recover),
                style = interStyle(12.dp, FontWeight.SemiBold),
                color = ink
            )
        }
    }
}

@Composable
private fun NameBlock(
    state: MinimalOnboardingState,
    nameSize: Dp,
    colors: MinimalColors,
    night: Boolean,
    nameFocus: FocusRequester,
    onNameChanged: (String) -> Unit,
    onDigitsEntered: (Int) -> Unit,
    onReroll: () -> Unit,
    onDone: () -> Unit,
) {
    val rotation by animateFloatAsState(
        targetValue = state.rerollCount * 90f,
        animationSpec = tween(550, easing = RerollEasing),
        label = "reroll"
    )

    Box {
        Column {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = nameSize * 2 * NAME_LINE_HEIGHT),
                contentAlignment = Alignment.BottomStart
            ) {
                UsernameField(
                    name = state.name,
                    size = nameSize,
                    landings = state.landings,
                    ink = colors.ink,
                    focusRequester = nameFocus,
                    onNameChanged = onNameChanged,
                    onDone = onDone
                )
                if (state.name.isEmpty()) {
                    NovaText(
                        text = stringResource(RCommon.string.minimal_onboarding_placeholder),
                        style = nameTextStyle(nameSize, colors.ink.copy(alpha = 0.3f))
                    )
                }
            }

            Row(verticalAlignment = Alignment.CenterVertically) {
                NumberField(
                    digits = state.digits,
                    size = nameSize,
                    landings = state.landings,
                    ink = colors.ink,
                    onDigitsEntered = onDigitsEntered
                )

                Box(Modifier.weight(1f))

                // only as tall as the icon, so a shrunk number's row shrinks with it; Compose still takes a touch
                // within the minimum touch target around it
                Box(
                    modifier = Modifier
                        .width(RerollWidth)
                        .height(RerollIconSize)
                        .clickable(
                            interactionSource = remember { MutableInteractionSource() },
                            indication = null,
                            role = Role.Button,
                            onClickLabel = stringResource(RCommon.string.minimal_onboarding_reroll),
                            onClick = onReroll
                        ),
                    contentAlignment = Alignment.Center
                ) {
                    NovaIcon(
                        imageVector = RerollIcon,
                        contentDescription = stringResource(RCommon.string.minimal_onboarding_reroll),
                        tint = colors.ink.copy(alpha = 0.55f),
                        modifier = Modifier
                            .size(RerollIconSize)
                            .rotate(rotation)
                    )
                }
            }
        }

        AnimatedContent(
            targetState = state.hint,
            transitionSpec = { fadeIn(tween(200)) togetherWith fadeOut(tween(200)) },
            label = "hint",
            modifier = Modifier
                .align(Alignment.BottomStart)
                .offset(y = HintHeight + HintGap)
        ) { hint ->
            if (hint != null) HintLabel(hint = hint, ink = colors.ink, night = night)
        }
    }
}

/** How tall the name's text lays out at full size: the font reaches past its line height, so it is measured. */
private class NameHeights(val oneLine: Float, val twoLines: Float)

/**
 * The name's size that fits its two lines and the number's row into [room]: both scale with the name, but the
 * number's row never gets shorter than the dice beside it.
 */
private fun Density.nameSizeFitting(room: Float, full: NameHeights): Dp {
    val nameLines = maxOf(full.twoLines, (NameFullSize * 2 * NAME_LINE_HEIGHT).toPx())
    val dice = RerollIconSize.toPx()
    val evenly = room / (nameLines + full.oneLine)
    val scale = if (evenly * full.oneLine >= dice) evenly else (room - dice) / nameLines
    return (NameFullSize * scale.coerceAtMost(1f)).coerceAtLeast(NameMinimumSize)
}

/** How the check of a typed name goes, under the name; it takes no room, so nothing moves when it comes and goes. */
@Composable
private fun HintLabel(hint: NameHint, ink: Color, night: Boolean) {
    val color = when (hint.tone) {
        HintTone.GOOD -> ink
        HintTone.BAD -> if (night) Color(red = 1f, green = 0.478f, blue = 0.478f) else Color(red = 0.851f, green = 0.212f, blue = 0.243f)
        HintTone.QUIET, HintTone.WAITING -> ink.copy(alpha = 0.6f)
    }
    val text = when (hint) {
        NameHint.TOO_SHORT -> stringResource(RCommon.string.minimal_onboarding_hint_too_short, MIN_USERNAME_LENGTH)
        NameHint.CHECKING -> stringResource(RCommon.string.minimal_onboarding_hint_checking)
        NameHint.AVAILABLE -> stringResource(RCommon.string.pick_username_state_available)
        NameHint.TAKEN -> stringResource(RCommon.string.pick_username_state_taken)
        NameHint.INVALID -> stringResource(RCommon.string.pick_username_state_invalid)
        NameHint.FAILED -> stringResource(RCommon.string.minimal_onboarding_hint_failed)
        NameHint.CREATING -> stringResource(RCommon.string.minimal_onboarding_hint_creating)
        NameHint.CHECK_FAILED_RETRY -> stringResource(RCommon.string.minimal_onboarding_hint_check_failed_retry)
        NameHint.NEW_NUMBER -> stringResource(RCommon.string.pick_username_just_claimed_new_digit)
        NameHint.NOT_CREATED -> stringResource(RCommon.string.minimal_onboarding_hint_not_created)
    }
    val style = interStyle(14.dp, FontWeight.Medium)

    Row(
        modifier = Modifier.height(HintHeight),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        when (hint.tone) {
            HintTone.WAITING -> NovaCircularProgressIndicator(
                modifier = Modifier.size(12.dp),
                color = ink.copy(alpha = 0.6f),
                strokeWidth = 1.5.dp,
                trackColor = Color.Transparent
            )

            HintTone.GOOD -> NovaText(text = "✓", style = style, color = color)
            HintTone.QUIET, HintTone.BAD -> Unit
        }
        NovaText(text = text, style = style, color = color)
    }
}

@Composable
private fun Footer(
    colors: MinimalColors,
    canContinue: Boolean,
    creating: Boolean,
    onContinue: () -> Unit,
    onTermsClicked: () -> Unit,
    onPrivacyPolicyClicked: () -> Unit,
) {
    val terms = stringResource(RCommon.string.minimal_onboarding_terms)
    val privacyPolicy = stringResource(RCommon.string.claim_username_privacy_policy)
    val fullText = stringResource(RCommon.string.claim_username_terms_privacy_consent, terms, privacyPolicy)
    val linkStyles = TextLinkStyles(style = SpanStyle(color = colors.ink.copy(alpha = 0.85f)))
    val consent = buildAnnotatedString {
        append(fullText)
        val termsStart = fullText.indexOf(terms)
        addLink(LinkAnnotation.Clickable(tag = "terms", styles = linkStyles) { onTermsClicked() }, termsStart, termsStart + terms.length)
        val privacyStart = fullText.indexOf(privacyPolicy)
        addLink(
            LinkAnnotation.Clickable(tag = "privacy", styles = linkStyles) { onPrivacyPolicyClicked() },
            privacyStart,
            privacyStart + privacyPolicy.length
        )
    }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(top = 24.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(16.dp)
    ) {
        Box(Modifier.weight(1f)) {
            NovaText(
                text = consent,
                style = interStyle(12.dp, FontWeight.Normal),
                color = colors.ink.copy(alpha = 0.55f),
                modifier = Modifier.widthIn(max = 250.dp)
            )
        }

        ContinueButton(
            enabled = canContinue,
            busy = creating,
            ink = colors.ink,
            paper = colors.paper,
            onClick = onContinue
        )
    }
}

/** Three more generated names above the keys: a tap swaps one in, like the dice. */
@Composable
private fun SuggestionBar(
    names: ImmutableList<String>,
    ink: Color,
    background: Color,
    onPick: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier = modifier
            .fillMaxWidth()
            .height(SuggestionBarHeight)
            .background(background)
            .padding(horizontal = 8.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        names.forEachIndexed { index, name ->
            if (index > 0) {
                Box(
                    Modifier
                        .width(1.dp)
                        .height(24.dp)
                        .background(ink.copy(alpha = 0.12f))
                )
            }
            Box(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxHeight()
                    .clickable { onPick(name) },
                contentAlignment = Alignment.Center
            ) {
                NovaText(
                    text = name,
                    style = interStyle(16.dp, FontWeight.Normal),
                    color = ink,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
    }
}

@Composable
private fun interStyle(size: Dp, weight: FontWeight): TextStyle {
    val fontSize: TextUnit = with(LocalDensity.current) { size.toSp() }
    return TextStyle(fontFamily = PolkadotFontFamilies.inter, fontWeight = weight, fontSize = fontSize)
}
