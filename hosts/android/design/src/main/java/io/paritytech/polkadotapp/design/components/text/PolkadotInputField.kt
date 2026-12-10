@file:OptIn(ExperimentalMaterial3Api::class)

package io.paritytech.polkadotapp.design.components.text

import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.isSpecified
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.design.theme.PolkadotTheme

@Composable
fun PolkadotInputField(
    value: String,
    onValueChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    readOnly: Boolean = false,
    singleLine: Boolean = true,
    maxLines: Int = if (singleLine) 1 else Int.MAX_VALUE,
    textStyle: TextStyle = PolkadotTheme.typography.body.large,
    cursorBrush: Brush = SolidColor(PolkadotTheme.colors.fg.primary),
    visualTransformation: VisualTransformation = VisualTransformation.None,
    keyboardOptions: KeyboardOptions = KeyboardOptions.Default,
    keyboardActions: KeyboardActions = KeyboardActions.Default,
    label: @Composable (() -> Unit)? = null,
    placeholder: @Composable (() -> Unit)? = null,
    leadingIcon: @Composable (() -> Unit)? = null,
    suffix: @Composable (() -> Unit)? = null,
    container: @Composable () -> Unit = {},
    contentPadding: PaddingValues = PaddingValues(0.dp),
) {
    val interactionSource = remember { MutableInteractionSource() }
    val isFocused by interactionSource.collectIsFocusedAsState()

    BasicTextField(
        modifier = modifier,
        value = value,
        onValueChange = onValueChange,
        enabled = enabled,
        readOnly = readOnly,
        singleLine = singleLine,
        maxLines = maxLines,
        cursorBrush = cursorBrush,
        textStyle = if (textStyle.color.isSpecified) {
            textStyle
        } else {
            textStyle.copy(color = PolkadotTheme.colors.fg.primary)
        },
        visualTransformation = visualTransformation,
        keyboardOptions = keyboardOptions,
        keyboardActions = keyboardActions,
        interactionSource = interactionSource,
        decorationBox = { innerTextField ->
            TextFieldDefaults.DecorationBox(
                value = value,
                innerTextField = {
                    InnerTextFieldWithPlaceholder(
                        // An unfocused field with a label shows the label where the placeholder would go.
                        placeholder = placeholder.takeIf { value.isEmpty() && (label == null || isFocused) },
                        innerTextField = innerTextField,
                    )
                },
                enabled = enabled,
                singleLine = singleLine,
                visualTransformation = VisualTransformation.None,
                interactionSource = interactionSource,
                container = container,
                contentPadding = contentPadding,
                label = label,
                leadingIcon = leadingIcon,
                suffix = suffix,
            )
        },
    )
}

// Drawn before the text so the caret stays on top: Material lays its own placeholder over the caret.
@Composable
private fun InnerTextFieldWithPlaceholder(
    placeholder: @Composable (() -> Unit)?,
    innerTextField: @Composable () -> Unit,
) {
    Box(
        contentAlignment = Alignment.CenterStart,
        propagateMinConstraints = true,
    ) {
        if (placeholder != null) {
            CompositionLocalProvider(
                LocalContentColor provides PolkadotTheme.colors.fg.disabled,
                LocalTextStyle provides LocalTextStyle.current.merge(PolkadotTheme.typography.body.large),
                content = placeholder,
            )
        }

        innerTextField()
    }
}
