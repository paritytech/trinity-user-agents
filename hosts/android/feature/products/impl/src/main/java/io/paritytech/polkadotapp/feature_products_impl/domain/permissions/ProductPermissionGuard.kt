package io.paritytech.polkadotapp.feature_products_impl.domain.permissions

import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.handlers.ProductPermissionHandler
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.models.ProductPermission
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.models.ProductPermission.RemotePermission
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.truapi.ProductId
import javax.inject.Inject

interface ProductPermissionGuard {
    /**
     * Consumes a previously issued one-time grant. If none exists and the permission is not permanently
     * granted, prompts the user for a decision (AllowOnce, AllowAlways, Deny).
     */
    suspend fun consumePermission(productId: ProductId, permission: ProductPermission): Boolean

    /**
     * Read-only query: returns whether the permission is currently granted, either via an
     * unconsumed one-time grant or a permanent grant. Never prompts the user and never
     * consumes a one-time grant.
     *
     * Use this to silently gate behaviour; use [consumePermission]
     * when a missing permission should trigger a prompt.
     */
    suspend fun check(productId: ProductId, permission: ProductPermission): Boolean
}

class RealProductPermissionGuard @Inject constructor(
    private val remotePermissionHandler: ProductPermissionHandler<RemotePermission>,
    private val accountAccessHandler: ProductPermissionHandler<ProductPermission.AccountAccess>,
    private val balanceAccessHandler: ProductPermissionHandler<ProductPermission.BalanceAccess>,
    private val deviceCapabilityHandler: ProductPermissionHandler<ProductPermission.DeviceCapability>,
    private val userIdentityAccessHandler: ProductPermissionHandler<ProductPermission.UserIdentityAccess>,
    private val nftPurseReadHandler: ProductPermissionHandler<ProductPermission.NftPurseRead>,
    private val repository: ProductPermissionRepository,
) : ProductPermissionGuard {
    private val requestMutex = Mutex()

    override suspend fun consumePermission(productId: ProductId, permission: ProductPermission): Boolean {
        if (repository.consumeOneTimeGrant(productId, permission)) return true

        return requestMutex.withLock {
            // A concurrent request may have issued a one-time grant while we waited for the lock
            if (repository.consumeOneTimeGrant(productId, permission)) return@withLock true

            requestUnderLock(productId, permission).also {
                // Consume the one-time grant the request might have just issued
                repository.consumeOneTimeGrant(productId, permission)
            }
        }
    }

    override suspend fun check(productId: ProductId, permission: ProductPermission): Boolean {
        if (repository.isDenied(productId, permission)) return false
        if (repository.hasOneTimeGrant(productId, permission)) return true

        return when (permission) {
            is RemotePermission -> remotePermissionHandler.isGranted(productId, permission)
            is ProductPermission.AccountAccess -> accountAccessHandler.isGranted(productId, permission)
            is ProductPermission.BalanceAccess -> balanceAccessHandler.isGranted(productId, permission)
            is ProductPermission.DeviceCapability -> deviceCapabilityHandler.isGranted(productId, permission)
            is ProductPermission.UserIdentityAccess -> userIdentityAccessHandler.isGranted(productId, permission)
            is ProductPermission.NftPurseRead -> nftPurseReadHandler.isGranted(productId, permission)
        }
    }

    /**
     * Performs the actual permission request. Must be called while [requestMutex] is held so that
     * only one request prompt is in flight at a time. [check] runs lock-free and may be called concurrently.
     */
    private suspend fun requestUnderLock(productId: ProductId, permission: ProductPermission): Boolean {
        // A concurrent request may have granted this while we waited for the lock
        if (check(productId, permission)) return true

        return repository.withPermissionRequest(productId) {
            if (repository.isDenied(productId, permission)) return@withPermissionRequest false
            when (permission) {
                is RemotePermission -> remotePermissionHandler.request(productId, permission)
                is ProductPermission.AccountAccess -> accountAccessHandler.request(productId, permission)
                is ProductPermission.BalanceAccess -> balanceAccessHandler.request(productId, permission)
                is ProductPermission.DeviceCapability -> deviceCapabilityHandler.request(productId, permission)
                is ProductPermission.UserIdentityAccess -> userIdentityAccessHandler.request(productId, permission)
                is ProductPermission.NftPurseRead -> nftPurseReadHandler.request(productId, permission)
            }
        }
    }
}
