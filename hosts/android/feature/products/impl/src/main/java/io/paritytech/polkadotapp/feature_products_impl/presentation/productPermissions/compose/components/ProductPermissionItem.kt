package io.paritytech.polkadotapp.feature_products_impl.presentation.productPermissions.compose.components

import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import io.paritytech.polkadotapp.design.components.compound.NovaSwitch
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.models.AllowanceAccountSelector
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.models.DeviceCapabilityType
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.models.ProductPermission
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.models.ProductPermissionStatus
import io.paritytech.polkadotapp.feature_products_impl.presentation.permissionPrompt.compose.ownerName
import io.paritytech.polkadotapp.common.R as RCommon
import io.paritytech.polkadotapp.feature_products_impl.domain.hostApi.NativeMediaPermissionStatus
import uniffi.truapi.HostDevicePermissionRequest
import uniffi.truapi.PermissionAuthorizationRequest

@Composable
internal fun ProductPermissionItem(permissionStatus: ProductPermissionStatus, onToggle: () -> Unit) {
    PermissionItem(permissionStatus.permission.displayName(), permissionStatus.permission.displayDescription(), permissionStatus.granted, onToggle)
}

@Composable
internal fun NativeMediaPermissionItem(permission: NativeMediaPermissionStatus, onToggle: () -> Unit) {
    val (title, description) = when (val request = permission.request) {
        is PermissionAuthorizationRequest.Calling -> stringResource(RCommon.string.product_permission_type_calling) to
            stringResource(RCommon.string.product_permission_calling_description)
        is PermissionAuthorizationRequest.Device -> {
            val capability = if (request.v1 == HostDevicePermissionRequest.CAMERA) DeviceCapabilityType.Camera else DeviceCapabilityType.Microphone
            stringResource(capability.nameRes()) to stringResource(RCommon.string.product_permission_capture_description)
        }
        else -> error("Not a Media permission")
    }
    PermissionItem(title, description, permission.granted, onToggle)
}

@Composable
private fun PermissionItem(title: String, description: String, granted: Boolean, onToggle: () -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onToggle)
            .padding(
                horizontal = PolkadotTheme.spacings.large,
                vertical = PolkadotTheme.spacings.extraMedium
            ),
        horizontalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.extraMedium),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Column(modifier = Modifier.weight(1f)) {
            NovaText(
                text = title,
                style = PolkadotTheme.typography.title.large,
                color = PolkadotTheme.colors.fg.primary
            )
            NovaText(
                text = description,
                style = PolkadotTheme.typography.body.medium,
                color = PolkadotTheme.colors.fg.tertiary
            )
        }
        NovaSwitch(checked = granted, onCheckedChange = { onToggle() })
    }
}

@Composable
private fun ProductPermission.displayName(): String {
    return when (this) {
        is ProductPermission.DeviceCapability -> stringResource(capability.nameRes())
        is ProductPermission.AccountAccess -> targetProductId.value
        is ProductPermission.BalanceAccess -> stringResource(RCommon.string.product_permission_type_balance_access)
        is ProductPermission.UserIdentityAccess -> stringResource(RCommon.string.product_permission_type_user_identity_access)
        ProductPermission.ChatAuthority -> stringResource(RCommon.string.product_permission_type_chat_authority)
        ProductPermission.ProfileDisclosure -> stringResource(RCommon.string.product_permission_type_profile_disclosure)
        is ProductPermission.StatementStoreAllowance -> {
            val account = when (val selector = derivationIndex) {
                null -> stringResource(RCommon.string.product_permission_allowance_legacy_account)
                is AllowanceAccountSelector.Index -> stringResource(RCommon.string.product_permission_allowance_index_account, selector.value.toString())
                is AllowanceAccountSelector.Raw -> stringResource(RCommon.string.product_permission_allowance_raw_account, selector.value.toString())
            }
            stringResource(RCommon.string.product_permission_type_allowance, account)
        }
        is ProductPermission.NftPurseRead -> ownerName()
        is ProductPermission.RemotePermission.NetworkAccess -> domain
        is ProductPermission.RemotePermission.NetworkAccessSet -> domains.joinToString(", ")
        ProductPermission.RemotePermission.WebRtcAccess -> stringResource(RCommon.string.product_permission_type_webrtc)
        ProductPermission.RemotePermission.ChainSubmitAccess -> stringResource(RCommon.string.product_permission_type_chain_submit)
        ProductPermission.RemotePermission.StatementSubmitAccess -> stringResource(RCommon.string.product_permission_type_statement_submit)
        ProductPermission.RemotePermission.PreimageSubmitAccess -> stringResource(RCommon.string.product_permission_type_preimage_submit)
        is ProductPermission.RemotePermission.JamPeersAccess -> stringResource(RCommon.string.product_permission_jam_peers_label, shortGenesis)
    }
}

@Composable
private fun ProductPermission.displayDescription(): String {
    val description = stringResource(descriptionRes())
    return if (this is ProductPermission.RemotePermission.JamPeersAccess) {
        "$description\n$genesis"
    } else {
        description
    }
}

@StringRes
private fun DeviceCapabilityType.nameRes(): Int = when (this) {
    DeviceCapabilityType.Notifications -> RCommon.string.product_permission_capability_notifications
    DeviceCapabilityType.Camera -> RCommon.string.product_permission_capability_camera
    DeviceCapabilityType.Microphone -> RCommon.string.product_permission_capability_microphone
    DeviceCapabilityType.Bluetooth -> RCommon.string.product_permission_capability_bluetooth
    DeviceCapabilityType.NFC -> RCommon.string.product_permission_capability_nfc
    DeviceCapabilityType.Location -> RCommon.string.product_permission_capability_location
    DeviceCapabilityType.Clipboard -> RCommon.string.product_permission_capability_clipboard
    DeviceCapabilityType.Biometrics -> RCommon.string.product_permission_capability_biometrics
    DeviceCapabilityType.OpenUrl -> RCommon.string.product_permission_capability_open_url
    DeviceCapabilityType.Motion -> RCommon.string.product_permission_capability_motion
}

@StringRes
private fun ProductPermission.descriptionRes(): Int = when (this) {
    is ProductPermission.DeviceCapability -> RCommon.string.product_permission_type_device_capability
    is ProductPermission.AccountAccess -> RCommon.string.product_permission_type_account_access
    is ProductPermission.BalanceAccess -> RCommon.string.product_permission_type_balance_access_description
    is ProductPermission.UserIdentityAccess -> RCommon.string.product_permission_type_user_identity_access_description
    ProductPermission.ChatAuthority -> RCommon.string.product_permission_chat_authority_description
    ProductPermission.ProfileDisclosure -> RCommon.string.product_permission_profile_disclosure_description
    is ProductPermission.StatementStoreAllowance -> RCommon.string.product_permission_allowance_description
    is ProductPermission.NftPurseRead -> RCommon.string.product_permission_type_nft_purse_read_description
    is ProductPermission.RemotePermission.NetworkAccess -> RCommon.string.product_permission_type_network_access
    is ProductPermission.RemotePermission.JamPeersAccess -> RCommon.string.product_permission_type_jam_peers
    is ProductPermission.RemotePermission.NetworkAccessSet -> RCommon.string.product_permission_type_network_access
    ProductPermission.RemotePermission.WebRtcAccess,
    ProductPermission.RemotePermission.ChainSubmitAccess,
    ProductPermission.RemotePermission.StatementSubmitAccess,
    ProductPermission.RemotePermission.PreimageSubmitAccess -> RCommon.string.product_permission_type_remote
}
