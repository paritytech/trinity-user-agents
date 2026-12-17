package io.paritytech.polkadotapp.app.root.presentation.debug.deviceGroups.compose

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
import io.paritytech.polkadotapp.app.root.presentation.debug.deviceGroups.DeviceGroupsContract
import io.paritytech.polkadotapp.app.root.presentation.debug.deviceGroups.DeviceGroupsState
import io.paritytech.polkadotapp.design.components.compound.NovaSwitch
import io.paritytech.polkadotapp.design.components.icon.NovaIcons
import io.paritytech.polkadotapp.design.components.icon.vectors.Close
import io.paritytech.polkadotapp.design.components.menu.PolkadotMenuList
import io.paritytech.polkadotapp.design.components.menu.PolkadotMenuListItem
import io.paritytech.polkadotapp.design.components.spacer.VerticalSpacer
import io.paritytech.polkadotapp.design.components.surface.PolkadotSurface
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.design.components.topbar.PolkadotTopBar
import io.paritytech.polkadotapp.design.components.topbar.TopBarTitleAlignment
import io.paritytech.polkadotapp.design.components.topbar.rememberTopBarAction
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.tools_remoteconfig_api.DeviceGroup
import kotlinx.collections.immutable.persistentListOf
import io.paritytech.polkadotapp.common.R as RCommon

@Composable
fun DeviceGroupsScreen(contract: DeviceGroupsContract) {
    val state by contract.state.collectAsStateWithLifecycle()

    DeviceGroupsScreenInternal(
        state = state,
        onBackClick = contract::onBackClick,
        onInstallationIdClick = contract::onInstallationIdClick,
        onMembershipToggled = contract::onMembershipToggled,
    )
}

@Composable
private fun DeviceGroupsScreenInternal(
    state: DeviceGroupsState,
    onBackClick: () -> Unit,
    onInstallationIdClick: () -> Unit,
    onMembershipToggled: (groupId: String, isMember: Boolean) -> Unit,
) {
    PolkadotSurface {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .safeDrawingPadding()
                .verticalScroll(rememberScrollState())
        ) {
            PolkadotTopBar(
                title = stringResource(RCommon.string.debug_menu_device_groups),
                navigationAction = rememberTopBarAction(
                    action = onBackClick,
                    icon = NovaIcons.Close
                ),
                titleAlignment = TopBarTitleAlignment.Center,
            )

            VerticalSpacer { large }

            PolkadotMenuList(modifier = Modifier.padding(horizontal = PolkadotTheme.spacings.large)) {
                PolkadotMenuListItem(
                    title = { NovaText(text = stringResource(RCommon.string.device_groups_installation_id)) },
                    trailing = { DeviceValue(state.installationId) },
                    onClick = onInstallationIdClick
                )
                PolkadotMenuListItem(
                    title = { NovaText(text = stringResource(RCommon.string.device_groups_environment)) },
                    trailing = { DeviceValue(state.environment) },
                    onClick = null
                )
            }

            VerticalSpacer { large }

            if (state.groups.isEmpty()) {
                NovaText(
                    modifier = Modifier.padding(horizontal = PolkadotTheme.spacings.large),
                    text = stringResource(RCommon.string.device_groups_empty),
                    style = PolkadotTheme.typography.body.large,
                    color = PolkadotTheme.colors.fg.secondary
                )
            } else {
                PolkadotMenuList(modifier = Modifier.padding(horizontal = PolkadotTheme.spacings.large)) {
                    state.groups.forEach { group ->
                        PolkadotMenuListItem(
                            title = { NovaText(text = group.id) },
                            trailing = {
                                NovaSwitch(
                                    checked = group.isMember,
                                    onCheckedChange = { isMember -> onMembershipToggled(group.id, isMember) },
                                    enabled = !state.isChanging
                                )
                            },
                            onClick = { onMembershipToggled(group.id, !group.isMember) }.takeUnless { state.isChanging }
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun DeviceValue(value: String) {
    NovaText(
        text = value,
        style = PolkadotTheme.typography.body.mediumEmphasized,
        color = PolkadotTheme.colors.fg.secondary
    )
}

@Preview
@Composable
private fun DeviceGroupsScreenPreview() {
    PolkadotTheme {
        DeviceGroupsScreenInternal(
            state = DeviceGroupsState(
                installationId = "eXa7kq2Vt0u5mPz1RbN3fQ",
                environment = "nightly",
                groups = persistentListOf(
                    DeviceGroup(id = "payments", isMember = false),
                    DeviceGroup(id = "tester", isMember = true),
                ),
                isChanging = false,
            ),
            onBackClick = {},
            onInstallationIdClick = {},
            onMembershipToggled = { _, _ -> },
        )
    }
}
