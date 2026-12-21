@file:OptIn(ExperimentalTime::class)

package io.paritytech.polkadotapp.feature_products_impl.domain.hostApi

import androidx.compose.ui.graphics.Color
import io.paritytech.polkadotapp.chains.multiNetwork.ChainRegistry
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.GenesisHash
import io.paritytech.polkadotapp.chains.multiNetwork.connection.ConnectionSecrets
import io.paritytech.polkadotapp.chains.multiNetwork.connection.saturateNodeUrls
import io.paritytech.polkadotapp.chains.multiNetwork.getChain
import io.paritytech.polkadotapp.chains.util.wssNodes
import io.paritytech.polkadotapp.design.theme.AppTheme
import io.paritytech.polkadotapp.design.theme.AppThemeSelector
import io.paritytech.polkadotapp.feature_products_impl.domain.notifications.NotificationId
import io.paritytech.polkadotapp.feature_products_impl.domain.notifications.ProductNotificationScheduler
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.RealProductPermissionRequester
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.handlers.DeviceCapabilityPermissionHandler
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.models.DeviceCapabilityType
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.models.PermissionDecision
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.models.ProductPermission
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.models.ProductPermissionDeniedException
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.models.RemotePermissionRequest
import io.paritytech.polkadotapp.tools_ipfs_api.IpfsContentLookup
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map
import uniffi.truapi.ProductId
import javax.inject.Inject
import kotlin.time.ExperimentalTime
import kotlin.time.Instant

class HostApiInteractor @Inject constructor(
    private val chainRegistry: ChainRegistry,
    private val connectionSecrets: ConnectionSecrets,
    private val permissionRequester: RealProductPermissionRequester,
    private val deviceCapabilityPermissionHandler: DeviceCapabilityPermissionHandler,
    private val ipfsContentLookup: IpfsContentLookup,
    private val productNotificationPublisher: ProductNotificationPublisher,
    private val productNotificationScheduler: ProductNotificationScheduler,
    private val appThemeSelector: AppThemeSelector,
) {
    fun subscribeTheme(): Flow<ProductTheme> {
        return appThemeSelector.selectedTheme.map(AppTheme::toProductTheme)
    }

    suspend fun chainNodes(genesisHash: GenesisHash): Result<List<String>> = runCatching {
        val chain = chainRegistry.getChain(genesisHash)
        chain.nodes.wssNodes()
            .saturateNodeUrls(connectionSecrets)
            .map { it.saturatedUrl }
            // CoreChainConnections dials in list order, so an unshuffled list puts every user on the first node.
            .shuffled()
    }

    suspend fun lookupPreimage(hash: ByteArray): Result<ByteArray> {
        return ipfsContentLookup.lookupRawHash(hash)
    }

    suspend fun cancelNotificationAuthorized(callingProductId: ProductId, notificationId: NotificationId): Result<Unit> {
        return productNotificationScheduler.cancel(callingProductId, notificationId)
    }

    suspend fun requestDevicePermissionDecision(
        callingProductId: ProductId,
        capability: DeviceCapabilityType,
    ): Result<PermissionDecision> = runCatching {
        val permission = ProductPermission.DeviceCapability(capability)
        val decision = permissionRequester.prompt(callingProductId, permission)
        if (decision != PermissionDecision.Deny &&
            !deviceCapabilityPermissionHandler.requestOsPermissionIfNeeded(capability)
        ) {
            throw ProductPermissionDeniedException(permission)
        }
        decision
    }

    suspend fun requestRemotePermissionDecision(
        callingProductId: ProductId,
        request: RemotePermissionRequest,
    ): Result<PermissionDecision> = runCatching {
        permissionRequester.promptBatched(callingProductId, request.toDomainPermissions())
    }

    suspend fun requestBalanceAccessDecision(callingProductId: ProductId): Result<PermissionDecision> = runCatching {
        permissionRequester.prompt(callingProductId, ProductPermission.BalanceAccess)
    }

    suspend fun requestNftPurseReadDecision(
        callingProductId: ProductId,
        ownerProductId: ProductId?,
    ): Result<PermissionDecision> = runCatching {
        permissionRequester.prompt(callingProductId, ProductPermission.NftPurseRead(ownerProductId))
    }

    suspend fun publishNotificationAuthorized(
        callingProductId: ProductId,
        title: String?,
        text: String,
        deeplink: String?,
        scheduledAt: Instant?
    ): Result<NotificationId> {
        return if (scheduledAt == null) {
            val id = NotificationId.generate(callingProductId)
            productNotificationPublisher.publishNotification(id, callingProductId, title, text, deeplink)
            Result.success(id)
        } else {
            productNotificationScheduler.schedule(callingProductId, title, text, deeplink, scheduledAt)
        }
    }
}

data class ProductTheme(val name: String, val variant: ThemeVariant)

enum class ThemeVariant { Light, Dark }

private fun AppTheme.toProductTheme(): ProductTheme = ProductTheme(
    name = productThemeName,
    variant = if (colors().bg.surface.main.isLight) ThemeVariant.Light else ThemeVariant.Dark,
)

private val AppTheme.productThemeName: String
    get() = when (this) {
        is AppTheme.Berlin -> if (night) "berlinNight" else "berlinDay"
        is AppTheme.Designed -> name.replaceFirstChar(Char::lowercaseChar)
        is AppTheme.Hue -> id
    }

// Perceived-brightness (Rec. 601 luma) of the surface color
private val Color.isLight: Boolean
    get() = (0.299f * red + 0.587f * green + 0.114f * blue) > 0.5f

private fun RemotePermissionRequest.toDomainPermissions(): List<ProductPermission.RemotePermission> = when (this) {
    is RemotePermissionRequest.Remote -> domains.map { ProductPermission.RemotePermission.NetworkAccess(it) }
    RemotePermissionRequest.WebRtc -> listOf(ProductPermission.RemotePermission.WebRtcAccess)
    RemotePermissionRequest.ChainSubmit -> listOf(ProductPermission.RemotePermission.ChainSubmitAccess)
    RemotePermissionRequest.StatementSubmit -> listOf(ProductPermission.RemotePermission.StatementSubmitAccess)
    RemotePermissionRequest.PreimageSubmit -> listOf(ProductPermission.RemotePermission.PreimageSubmitAccess)
}
