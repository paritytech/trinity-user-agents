package io.paritytech.polkadotapp.feature_products_impl.domain.hostApi

import android.Manifest
import io.parity.truapi.TrUAPIProductExecution
import io.paritytech.polkadotapp.common.utils.getOrEmpty
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.mapCancellableCatching
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.EncryptedHostCoreStorage
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.ProductTrUAPIHostBridge
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIConfirmation
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIConfirmationLauncher
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIHostRuntimeProvider
import io.paritytech.polkadotapp.tools_media_connection_api.domain.nativeMedia.NativeMediaConsent
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.withContext
import uniffi.truapi.HostDevicePermissionRequest
import uniffi.truapi.PermissionAuthorizationRequest
import uniffi.truapi.PermissionAuthorizationStatus
import uniffi.truapi.ProductId
import javax.inject.Inject
import javax.inject.Singleton

data class NativeMediaPermissionStatus(
    val request: PermissionAuthorizationRequest,
    val granted: Boolean,
    val ownerAccountId: Long,
    val productId: String,
    val runtimeGeneration: Long,
)

internal fun HostDevicePermissionRequest.mediaManifestPermission(): String? = when (this) {
    HostDevicePermissionRequest.CAMERA -> Manifest.permission.CAMERA
    HostDevicePermissionRequest.MICROPHONE -> Manifest.permission.RECORD_AUDIO
    else -> null
}

/** Trusted settings for the same process runtime and physical policy slots as live products. */
@Singleton
class NativeMediaPermissions @Inject constructor(
    private val accounts: AccountRepository,
    private val runtimeProvider: TrUAPIHostRuntimeProvider,
    private val bridgeFactory: ProductTrUAPIHostBridge.Factory,
    private val confirmationLauncher: TrUAPIConfirmationLauncher,
    private val consent: NativeMediaConsent,
) {
    fun observeMediaPermissions(product: ProductId): Flow<List<NativeMediaPermissionStatus>> =
        combine(EncryptedHostCoreStorage.storageChanges, runtimeProvider.sessionRevision) { _, _ ->
            readMediaPermissions(product)
                .logFailure("Media permissions unavailable")
                .getOrEmpty()
        }

    private suspend fun readMediaPermissions(product: ProductId): Result<List<NativeMediaPermissionStatus>> =
        withPermissionAdmin(product) { execution ->
            runtimeProvider.withSessionMutation {
                val owner = accounts.getWalletAccount().id
                check(runtimeProvider.sessionOwner == owner) { "Wallet session changed" }
                val requests = listOfNotNull(
                    PermissionAuthorizationRequest.Device(HostDevicePermissionRequest.CAMERA),
                    PermissionAuthorizationRequest.Device(HostDevicePermissionRequest.MICROPHONE),
                    runCancellableCatching { execution.callingPermissionAuthorizationRequest() }.getOrNull(),
                )
                requests.map { request ->
                    NativeMediaPermissionStatus(request,
                        execution.permissionAuthorizationStatus(request) == PermissionAuthorizationStatus.AUTHORIZED,
                        owner, product.value, runtimeProvider.sessionRevision.value)
                }
            }
        }

    suspend fun toggleMediaPermission(product: ProductId, permission: NativeMediaPermissionStatus): Result<Unit> =
        withPermissionAdmin(product) { execution ->
            runtimeProvider.withSessionMutation { checkScope(product, permission, execution) }
            val request = permission.request
            val status = when {
                permission.granted -> PermissionAuthorizationStatus.NOT_DETERMINED
                askUser(product, request) -> PermissionAuthorizationStatus.AUTHORIZED
                else -> PermissionAuthorizationStatus.DENIED
            }
            runtimeProvider.withSessionMutation {
                checkScope(product, permission, execution)
                withContext(Dispatchers.IO) {
                    execution.setPermissionAuthorizationStatus(request, status)
                }
            }
            // Commit and enqueue happen atomically in the SDK. Never await a refresh under
            // the session mutation gate: refresh may need that same runtime to make progress.
            execution.awaitCoreStorageChanges()
        }

    private suspend fun askUser(product: ProductId, request: PermissionAuthorizationRequest): Boolean = when (request) {
        is PermissionAuthorizationRequest.Calling ->
            confirmationLauncher.awaitDecision(TrUAPIConfirmation.Calling(product))
        is PermissionAuthorizationRequest.Device ->
            consent.device(product.value, requireNotNull(request.v1.mediaManifestPermission()))
        else -> error("Not a Media permission")
    }

    private suspend fun checkScope(product: ProductId, permission: NativeMediaPermissionStatus, execution: TrUAPIProductExecution) {
        check(product.value == permission.productId &&
            runtimeProvider.sessionOwner == permission.ownerAccountId &&
            accounts.getWalletAccount().id == permission.ownerAccountId &&
            runtimeProvider.sessionRevision.value == permission.runtimeGeneration) { "Wallet session changed" }
        if (permission.request is PermissionAuthorizationRequest.Calling) {
            val current = execution.callingPermissionAuthorizationRequest() as? PermissionAuthorizationRequest.Calling
            check(current != null && current.network.contentEquals(permission.request.network) &&
                current.account.contentEquals(permission.request.account)) { "Calling identity changed" }
        }
    }

    private suspend fun <T> withPermissionAdmin(product: ProductId, block: suspend (TrUAPIProductExecution) -> T): Result<T> =
        runtimeProvider.runtime().mapCancellableCatching { runtime ->
            coroutineScope {
                val bridge = bridgeFactory.create(this)
                var opened: TrUAPIProductExecution? = null
                try {
                    withContext(Dispatchers.IO) { opened = bridge.openPermissionExecution(runtime, product) }
                    block(requireNotNull(opened))
                } finally {
                    opened?.close()
                }
            }
        }
}
