package io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags.compose

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.paritytech.polkadotapp.design.components.bottomsheet.NovaModalBottomSheet
import io.paritytech.polkadotapp.design.components.button.common.PolkadotButtonStyle
import io.paritytech.polkadotapp.design.components.button.default.PolkadotTextButton
import io.paritytech.polkadotapp.design.components.compound.NovaSwitch
import io.paritytech.polkadotapp.design.components.icon.NovaIcon
import io.paritytech.polkadotapp.design.components.icon.NovaIcons
import io.paritytech.polkadotapp.design.components.icon.vectors.Close
import io.paritytech.polkadotapp.design.components.icon.vectors.Edit
import io.paritytech.polkadotapp.design.components.menu.PolkadotMenuList
import io.paritytech.polkadotapp.design.components.menu.PolkadotMenuListItem
import io.paritytech.polkadotapp.design.components.menu.PolkadotMenuListScope
import io.paritytech.polkadotapp.design.components.spacer.VerticalSpacer
import io.paritytech.polkadotapp.design.components.surface.PolkadotSurface
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.design.components.text.PolkadotInputField
import io.paritytech.polkadotapp.design.components.topbar.PolkadotSearchField
import io.paritytech.polkadotapp.design.components.topbar.PolkadotTopBar
import io.paritytech.polkadotapp.design.components.topbar.TopBarTitleAlignment
import io.paritytech.polkadotapp.design.components.topbar.rememberTopBarAction
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags.FeatureFlagsContract
import io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags.FeatureFlagsState
import io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags.compose.components.ClearOverridesButton
import io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags.editedValue
import io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags.editorText
import io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags.rowText
import kotlinx.collections.immutable.persistentListOf
import uniffi.truapi.CoreRemoteConfig
import uniffi.truapi.CoreRemoteConfigState
import uniffi.truapi.CoreRemoteConfigValue
import io.paritytech.polkadotapp.common.R as RCommon

private const val ROW_VALUE_LINES = 2

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FeatureFlagsScreen(contract: FeatureFlagsContract) {
    val state by contract.state.collectAsStateWithLifecycle()
    var editedKey by remember { mutableStateOf<CoreRemoteConfig?>(null) }

    FeatureFlagsScreenInternal(
        state = state,
        onBackClick = contract::onBackClick,
        onFirebaseInstallationIdClick = contract::onFirebaseInstallationIdClick,
        onQueryChanged = contract::onQueryChanged,
        onValueEdited = contract::onValueEdited,
        onClearOverridesConfirmed = contract::onClearOverridesConfirmed,
        onEditClick = { key -> editedKey = key },
    )

    val edited = state.flags.firstOrNull { flag -> flag.key == editedKey }
    NovaModalBottomSheet(
        isVisible = edited != null,
        onDismissRequest = { editedKey = null },
    ) {
        if (edited != null) {
            ValueEditor(
                flag = edited,
                onCancel = { editedKey = null },
                onSave = { value ->
                    contract.onValueEdited(edited.key, value)
                    editedKey = null
                },
            )
        }
    }
}

@Composable
private fun FeatureFlagsScreenInternal(
    state: FeatureFlagsState,
    onBackClick: () -> Unit,
    onFirebaseInstallationIdClick: () -> Unit,
    onQueryChanged: (String) -> Unit,
    onValueEdited: (key: CoreRemoteConfig, value: CoreRemoteConfigValue) -> Unit,
    onClearOverridesConfirmed: () -> Unit,
    onEditClick: (key: CoreRemoteConfig) -> Unit,
) {
    PolkadotSurface {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .safeDrawingPadding()
        ) {
            PolkadotTopBar(
                title = stringResource(RCommon.string.debug_menu_feature_flags),
                navigationAction = rememberTopBarAction(
                    action = onBackClick,
                    icon = NovaIcons.Close
                ),
                titleAlignment = TopBarTitleAlignment.Center,
            )

            VerticalSpacer { large }

            PolkadotSearchField(
                modifier = Modifier.padding(horizontal = PolkadotTheme.spacings.large),
                value = state.query,
                onValueChange = onQueryChanged,
                onClear = { onQueryChanged("") },
                placeholder = stringResource(RCommon.string.feature_flags_search),
            )

            VerticalSpacer { large }

            key(state.query) {
                FlagList(
                    state = state,
                    onFirebaseInstallationIdClick = onFirebaseInstallationIdClick,
                    onValueEdited = onValueEdited,
                    onClearOverridesConfirmed = onClearOverridesConfirmed,
                    onEditClick = onEditClick,
                )
            }
        }
    }
}

@Composable
private fun FlagList(
    state: FeatureFlagsState,
    onFirebaseInstallationIdClick: () -> Unit,
    onValueEdited: (key: CoreRemoteConfig, value: CoreRemoteConfigValue) -> Unit,
    onClearOverridesConfirmed: () -> Unit,
    onEditClick: (key: CoreRemoteConfig) -> Unit,
) {
    Column(
        modifier = Modifier
            .verticalScroll(rememberScrollState())
            .padding(horizontal = PolkadotTheme.spacings.large)
    ) {
        if (state.query.isBlank()) {
            PolkadotMenuList {
                PolkadotMenuListItem(
                    title = { NovaText(text = stringResource(RCommon.string.feature_flags_firebase_installation_id)) },
                    description = { NovaText(text = state.firebaseInstallationId) },
                    onClick = onFirebaseInstallationIdClick.takeIf { state.firebaseInstallationId.isNotEmpty() }
                )
                PolkadotMenuListItem(
                    title = { NovaText(text = stringResource(RCommon.string.feature_flags_environment)) },
                    trailing = { SecondaryText(text = state.environment) },
                    onClick = null
                )
            }

            VerticalSpacer { large }

            val count = state.flags.count { it.overridden != null }
            if (count > 0) {
                ClearOverridesButton(count, onClearOverridesConfirmed)
                VerticalSpacer { large }
            }
        }

        if (state.flags.isNotEmpty()) {
            PolkadotMenuList {
                state.flags.forEach { flag ->
                    FlagItem(
                        flag = flag,
                        onValueEdited = { value -> onValueEdited(flag.key, value) },
                        onEditClick = { onEditClick(flag.key) },
                    )
                }
            }

            VerticalSpacer { large }
        }

        SecondaryText(
            text = if (state.flags.isEmpty() && state.query.isNotBlank()) {
                stringResource(RCommon.string.feature_flags_no_matches)
            } else {
                stringResource(RCommon.string.feature_flags_restart_hint)
            }
        )
        VerticalSpacer { large }
    }
}

@Composable
private fun PolkadotMenuListScope.FlagItem(
    flag: CoreRemoteConfigState,
    onValueEdited: (CoreRemoteConfigValue) -> Unit,
    onEditClick: () -> Unit,
) {
    val remoteValueNote: (@Composable () -> Unit)? = if (flag.overridden != null) {
        {
            NovaText(
                text = flag.remote
                    ?.let { remoteValue -> stringResource(RCommon.string.feature_flags_remote_value, flag.rowText(remoteValue)) }
                    ?: stringResource(RCommon.string.feature_flags_not_in_firebase),
                overflow = TextOverflow.Ellipsis,
                maxLines = ROW_VALUE_LINES,
            )
        }
    } else {
        null
    }

    when (val value = flag.value) {
        is CoreRemoteConfigValue.Bool -> PolkadotMenuListItem(
            title = { NovaText(text = flag.name) },
            description = remoteValueNote,
            trailing = {
                NovaSwitch(
                    checked = value.v1,
                    onCheckedChange = { enabled -> onValueEdited(CoreRemoteConfigValue.Bool(enabled)) }
                )
            },
            onClick = { onValueEdited(CoreRemoteConfigValue.Bool(!value.v1)) }
        )

        is CoreRemoteConfigValue.Number, is CoreRemoteConfigValue.Text -> PolkadotMenuListItem(
            title = { NovaText(text = flag.name) },
            description = {
                val valueText = flag.rowText(value)
                if (valueText.isNotEmpty()) {
                    NovaText(text = valueText, overflow = TextOverflow.Ellipsis, maxLines = ROW_VALUE_LINES)
                }
                remoteValueNote?.invoke()
            },
            trailing = {
                NovaIcon(
                    imageVector = NovaIcons.Edit,
                    contentDescription = stringResource(RCommon.string.common_edit),
                    tint = PolkadotTheme.colors.fg.secondary,
                )
            },
            onClick = onEditClick
        )
    }
}

@Composable
private fun ValueEditor(
    flag: CoreRemoteConfigState,
    onCancel: () -> Unit,
    onSave: (CoreRemoteConfigValue) -> Unit,
) {
    var draft by remember(flag.key) { mutableStateOf(flag.editorText()) }
    val isNumber = flag.value is CoreRemoteConfigValue.Number
    val edited = flag.editedValue(draft)

    Column(
        modifier = Modifier
            .imePadding()
            .verticalScroll(rememberScrollState())
            .padding(PolkadotTheme.spacings.large)
    ) {
        NovaText(
            text = flag.name,
            style = PolkadotTheme.typography.title.medium,
        )
        VerticalSpacer { medium }
        PolkadotSurface(
            shape = RoundedCornerShape(24.dp),
            color = PolkadotTheme.colors.bg.action.tertiary,
        ) {
            PolkadotInputField(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(max = 220.dp)
                    .padding(PolkadotTheme.spacings.mediumIncreased),
                value = draft,
                onValueChange = { input -> draft = if (isNumber) input.filter(Char::isDigit) else input },
                singleLine = isNumber,
                keyboardOptions = if (isNumber) {
                    KeyboardOptions(keyboardType = KeyboardType.Number)
                } else {
                    KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false)
                },
            )
        }
        VerticalSpacer { large }
        PolkadotTextButton(
            modifier = Modifier.fillMaxWidth(),
            text = stringResource(RCommon.string.common_save),
            enabled = edited != null,
            onClick = { edited?.let(onSave) },
        )
        // A long or hidden value cannot be typed back, and saving the Firebase value is what removes an override.
        val remote = flag.remote
        if (flag.overridden != null && remote != null) {
            VerticalSpacer { small }
            PolkadotTextButton(
                modifier = Modifier.fillMaxWidth(),
                text = stringResource(RCommon.string.feature_flags_use_firebase_value),
                style = PolkadotButtonStyle.ghost(),
                onClick = { onSave(remote) },
            )
        }
        VerticalSpacer { small }
        PolkadotTextButton(
            modifier = Modifier.fillMaxWidth(),
            text = stringResource(RCommon.string.common_cancel),
            style = PolkadotButtonStyle.secondary(),
            onClick = onCancel,
        )
    }
}

@Composable
private fun SecondaryText(
    modifier: Modifier = Modifier,
    text: String,
) {
    NovaText(
        modifier = modifier,
        text = text,
        style = PolkadotTheme.typography.body.mediumEmphasized,
        color = PolkadotTheme.colors.fg.secondary
    )
}

@Preview
@Composable
private fun FeatureFlagsScreenPreview() {
    PolkadotTheme {
        FeatureFlagsScreenInternal(
            state = FeatureFlagsState(
                firebaseInstallationId = "eXa7kq2Vt0u5mPz1RbN3fQ",
                environment = "nightly",
                query = "",
                flags = persistentListOf(
                    CoreRemoteConfigState(
                        key = CoreRemoteConfig.MATERIALS_ENABLED,
                        name = "materials_enabled",
                        remote = CoreRemoteConfigValue.Bool(false),
                        overridden = CoreRemoteConfigValue.Bool(true),
                        sensitive = false,
                        value = CoreRemoteConfigValue.Bool(true),
                    ),
                    CoreRemoteConfigState(
                        key = CoreRemoteConfig.APP_UPDATE_MINIMUM_BUILD_ANDROID,
                        name = "app_update_minimum_build_android",
                        remote = null,
                        overridden = CoreRemoteConfigValue.Number(1120),
                        sensitive = false,
                        value = CoreRemoteConfigValue.Number(1120),
                    ),
                    CoreRemoteConfigState(
                        key = CoreRemoteConfig.ISSUE_PROXY_API_KEY,
                        name = "issue_proxy_api_key",
                        remote = CoreRemoteConfigValue.Text("secret"),
                        overridden = null,
                        sensitive = true,
                        value = CoreRemoteConfigValue.Text("secret"),
                    ),
                ),
            ),
            onBackClick = {},
            onFirebaseInstallationIdClick = {},
            onQueryChanged = {},
            onValueEdited = { _, _ -> },
            onClearOverridesConfirmed = {},
            onEditClick = {},
        )
    }
}
