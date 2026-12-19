package io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags.compose

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.tooling.preview.Preview
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.design.components.compound.NovaSwitch
import io.paritytech.polkadotapp.design.components.icon.NovaIcons
import io.paritytech.polkadotapp.design.components.icon.vectors.Close
import io.paritytech.polkadotapp.design.components.menu.PolkadotMenuList
import io.paritytech.polkadotapp.design.components.menu.PolkadotMenuListItem
import io.paritytech.polkadotapp.design.components.menu.PolkadotMenuListScope
import io.paritytech.polkadotapp.design.components.spacer.VerticalSpacer
import io.paritytech.polkadotapp.design.components.surface.PolkadotSurface
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.design.components.topbar.PolkadotTopBar
import io.paritytech.polkadotapp.design.components.topbar.TopBarTitleAlignment
import io.paritytech.polkadotapp.design.components.topbar.rememberTopBarAction
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags.FeatureFlagsContract
import io.paritytech.polkadotapp.tools_remoteconfig_impl.presentation.featureFlags.FeatureFlagsState
import kotlinx.collections.immutable.persistentListOf
import uniffi.truapi.CoreFlag
import uniffi.truapi.CoreFlagState
import io.paritytech.polkadotapp.common.R as RCommon

@Composable
fun FeatureFlagsScreen(contract: FeatureFlagsContract) {
    val state by contract.state.collectAsStateWithLifecycle()

    FeatureFlagsScreenInternal(
        state = state,
        onBackClick = contract::onBackClick,
        onFirebaseInstallationIdClick = contract::onFirebaseInstallationIdClick,
        onFlagToggled = contract::onFlagToggled,
    )
}

@Composable
private fun FeatureFlagsScreenInternal(
    state: FeatureFlagsState,
    onBackClick: () -> Unit,
    onFirebaseInstallationIdClick: () -> Unit,
    onFlagToggled: (flag: CoreFlag, value: Boolean) -> Unit,
) {
    PolkadotSurface {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .safeDrawingPadding()
                .verticalScroll(rememberScrollState())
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

            PolkadotMenuList(modifier = Modifier.padding(horizontal = PolkadotTheme.spacings.large)) {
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

            when (val flags = state.flags) {
                is LoadingState.Loading -> Unit

                is LoadingState.Error -> SecondaryText(
                    modifier = Modifier.padding(horizontal = PolkadotTheme.spacings.large),
                    text = stringResource(RCommon.string.feature_flags_unavailable)
                )

                is LoadingState.Loaded -> {
                    PolkadotMenuList(modifier = Modifier.padding(horizontal = PolkadotTheme.spacings.large)) {
                        flags.data.forEach { flag ->
                            FlagItem(flag = flag, onToggled = { value -> onFlagToggled(flag.flag, value) })
                        }
                    }

                    VerticalSpacer { large }

                    SecondaryText(
                        modifier = Modifier.padding(horizontal = PolkadotTheme.spacings.large),
                        text = stringResource(RCommon.string.feature_flags_restart_hint)
                    )
                }
            }
        }
    }
}

@Composable
private fun PolkadotMenuListScope.FlagItem(
    flag: CoreFlagState,
    onToggled: (Boolean) -> Unit,
) {
    val remoteValueNote: (@Composable () -> Unit)? = if (flag.overrideEnabled != null) {
        {
            NovaText(
                text = flag.remoteEnabled
                    ?.let { remoteValue -> stringResource(RCommon.string.feature_flags_remote_value, remoteValue.toString()) }
                    ?: stringResource(RCommon.string.feature_flags_not_in_firebase)
            )
        }
    } else {
        null
    }

    PolkadotMenuListItem(
        title = { NovaText(text = flag.key) },
        description = remoteValueNote,
        trailing = { NovaSwitch(checked = flag.enabled, onCheckedChange = onToggled) },
        onClick = { onToggled(!flag.enabled) }
    )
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
                flags = LoadingState.Loaded(
                    persistentListOf(
                        CoreFlagState(CoreFlag.MATERIALS_ENABLED, "materials_enabled", remoteEnabled = false, overrideEnabled = true, enabled = true),
                        CoreFlagState(CoreFlag.QUICKJS_ENABLED, "quickjs_enabled", remoteEnabled = null, overrideEnabled = true, enabled = true),
                        CoreFlagState(CoreFlag.COLLECTIBLES_ENABLED, "collectibles_enabled", remoteEnabled = true, overrideEnabled = null, enabled = true),
                    )
                ),
            ),
            onBackClick = {},
            onFirebaseInstallationIdClick = {},
            onFlagToggled = { _, _ -> },
        )
    }
}
