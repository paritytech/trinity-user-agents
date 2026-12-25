package io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags

import androidx.compose.runtime.Immutable
import io.paritytech.polkadotapp.tools_remoteconfig_impl.domain.kotlinValue
import kotlinx.collections.immutable.ImmutableList
import uniffi.truapi.CoreRemoteConfigState
import uniffi.truapi.CoreRemoteConfigValue

@Immutable
data class FeatureFlagsState(
    val firebaseInstallationId: String,
    val environment: String,
    val query: String,
    val flags: ImmutableList<CoreRemoteConfigState>,
)

// A value can be tens of kilobytes of JSON, which a list row must not lay out.
private const val ROW_TEXT_LENGTH = 120
private const val HIDDEN_VALUE = "••••••"

internal fun CoreRemoteConfigState.rowText(value: CoreRemoteConfigValue): String {
    val text = value.kotlinValue.toString()

    return if (sensitive && text.isNotEmpty()) HIDDEN_VALUE else text.take(ROW_TEXT_LENGTH)
}

internal fun CoreRemoteConfigState.editorText(): String = if (sensitive) "" else value.kotlinValue.toString()

internal fun CoreRemoteConfigState.editedValue(draft: String): CoreRemoteConfigValue? = when (value) {
    is CoreRemoteConfigValue.Number -> draft.toLongOrNull()?.let(CoreRemoteConfigValue::Number)
    is CoreRemoteConfigValue.Text -> if (sensitive && draft.isBlank()) null else CoreRemoteConfigValue.Text(draft)
    is CoreRemoteConfigValue.Bool -> null
}
