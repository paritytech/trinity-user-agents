package io.paritytech.polkadotapp.feature_products_impl.domain.permissions

import dagger.Lazy
import io.paritytech.polkadotapp.database.dao.ProductPermissionGrantDao
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.handlers.NetworkAccessPermissionHandler
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.models.ProductPermission
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.models.ProductPermissionDeniedException
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.models.ProductPermissionStatus
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIHostRuntimeProvider
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import uniffi.truapi.PermissionAuthorizationEntry
import uniffi.truapi.PermissionAuthorizationRequest
import uniffi.truapi.PermissionAuthorizationStatus
import uniffi.truapi.ProductId
import java.util.concurrent.ConcurrentHashMap
import javax.inject.Inject
import kotlin.coroutines.AbstractCoroutineContextElement
import kotlin.coroutines.CoroutineContext

interface ProductPermissionRepository {
    suspend fun isGranted(productId: ProductId, permission: ProductPermission): Boolean

    suspend fun isDenied(productId: ProductId, permission: ProductPermission): Boolean

    suspend fun isAnyGranted(productId: ProductId, permissionType: String, permissionKeys: List<String>): Boolean

    suspend fun grant(productId: ProductId, permission: ProductPermission)

    suspend fun grantOneTime(productId: ProductId, permission: ProductPermission)

    suspend fun consumeOneTimeGrant(productId: ProductId, permission: ProductPermission): Boolean

    suspend fun hasOneTimeGrant(productId: ProductId, permission: ProductPermission): Boolean

    suspend fun revoke(productId: ProductId, permission: ProductPermission)

    suspend fun getAllByProduct(productId: ProductId): List<ProductPermissionStatus>

    fun observeAllByProduct(productId: ProductId): Flow<List<ProductPermissionStatus>>

    fun observeHasAnyPermissionRequested(productId: ProductId): Flow<Boolean>

    suspend fun revokeAllByProduct(productId: ProductId)

    suspend fun withPermissionRequest(productId: ProductId, block: suspend () -> Boolean): Boolean
}

class RealProductPermissionRepository @Inject constructor(
    private val dao: ProductPermissionGrantDao,
    private val runtimeProvider: Lazy<TrUAPIHostRuntimeProvider>,
    private val changes: PermissionAuthorizationChanges,
) : ProductPermissionRepository {
    private class RequestRevision(val product: ProductId, val revision: ULong) :
        AbstractCoroutineContextElement(Key) {
        companion object Key : CoroutineContext.Key<RequestRevision>
    }

    private data class GrantKey(val product: ProductId, val request: PermissionAuthorizationRequest)
    private data class OneTimeGrant(val revision: ULong, val notification: Long)

    private val oneTimeGrants = ConcurrentHashMap<GrantKey, OneTimeGrant>()
    private val mutationMutex = Mutex()

    private suspend fun runtime() = runtimeProvider.get().runtime().getOrThrow()

    override suspend fun withPermissionRequest(productId: ProductId, block: suspend () -> Boolean): Boolean {
        canonicalEntries(productId)
        val runtime = runtime()
        val revision = runtime.permissionAuthorizationRevision(productId)
        return withContext(RequestRevision(productId, revision)) {
            try {
                block() && revision == runtime.permissionAuthorizationRevision(productId)
            } catch (_: ProductPermissionDeniedException) {
                false
            }
        }
    }

    override suspend fun grantOneTime(productId: ProductId, permission: ProductPermission) {
        mutationMutex.withLock {
            val current = runtime().permissionAuthorizationRevision(productId)
            val prompt = currentCoroutineContext()[RequestRevision]
            check(prompt == null || prompt.product == productId)
            val notification = changes.revision(productId)
            if ((prompt != null && prompt.revision != current) || isDenied(productId, permission)) {
                throw ProductPermissionDeniedException(permission)
            }
            oneTimeGrants[GrantKey(productId, permission.canonicalRequest())] = OneTimeGrant(current, notification)
        }
    }

    override suspend fun consumeOneTimeGrant(productId: ProductId, permission: ProductPermission): Boolean {
        val grant = oneTimeGrants.remove(GrantKey(productId, permission.canonicalRequest())) ?: return false
        return !isDenied(productId, permission) && isCurrent(productId, grant)
    }

    override suspend fun hasOneTimeGrant(productId: ProductId, permission: ProductPermission): Boolean {
        val key = GrantKey(productId, permission.canonicalRequest())
        val grant = oneTimeGrants[key] ?: return false
        if (isCurrent(productId, grant)) return !isDenied(productId, permission)
        oneTimeGrants.remove(key, grant)
        return false
    }

    private suspend fun isCurrent(productId: ProductId, grant: OneTimeGrant): Boolean =
        grant.revision == runtime().permissionAuthorizationRevision(productId) &&
            grant.notification == changes.revision(productId)

    override suspend fun isGranted(productId: ProductId, permission: ProductPermission): Boolean =
        canonicalEntries(productId).status(permission.canonicalRequest()) == PermissionAuthorizationStatus.AUTHORIZED

    override suspend fun isDenied(productId: ProductId, permission: ProductPermission): Boolean {
        val entries = canonicalEntries(productId)
        val status = if (permission is ProductPermission.RemotePermission.NetworkAccess) {
            NetworkAccessPermissionHandler.generateDomainCandidates(permission.domain).firstNotNullOfOrNull { domain ->
                entries.status(ProductPermission.RemotePermission.NetworkAccess(domain).canonicalRequest())
            }
        } else {
            entries.status(permission.canonicalRequest())
        }
        return status == PermissionAuthorizationStatus.DENIED
    }

    override suspend fun isAnyGranted(productId: ProductId, permissionType: String, permissionKeys: List<String>): Boolean {
        if (permissionKeys.isEmpty()) return false
        val entries = canonicalEntries(productId)
        // The caller orders network patterns by specificity. The first stored answer controls access.
        return permissionKeys.firstNotNullOfOrNull { key ->
            entries.status(ProductPermission.fromLocal(permissionType, key).canonicalRequest())
        } == PermissionAuthorizationStatus.AUTHORIZED
    }

    override suspend fun grant(productId: ProductId, permission: ProductPermission) =
        set(productId, permission, PermissionAuthorizationStatus.AUTHORIZED)

    override suspend fun revoke(productId: ProductId, permission: ProductPermission) =
        set(productId, permission, PermissionAuthorizationStatus.DENIED)

    private suspend fun set(productId: ProductId, permission: ProductPermission, status: PermissionAuthorizationStatus) {
        mutationMutex.withLock {
            val runtime = runtime()
            val request = permission.canonicalRequest()
            val prompt = currentCoroutineContext()[RequestRevision]
            if (prompt == null) {
                runtime.setPermissionAuthorizationStatus(productId, request, status)
            } else {
                check(prompt.product == productId)
                if (!runtime.setPermissionAuthorizationStatusIfCurrent(productId, request, status, prompt.revision)) {
                    throw ProductPermissionDeniedException(permission)
                }
            }
            if (status == PermissionAuthorizationStatus.DENIED) {
                oneTimeGrants.keys.removeAll { it.product == productId }
            }
        }
    }

    override suspend fun getAllByProduct(productId: ProductId): List<ProductPermissionStatus> =
        canonicalEntries(productId).mapNotNull { entry ->
            val permission = entry.request.legacyPermission() ?: return@mapNotNull null
            if (entry.status == PermissionAuthorizationStatus.NOT_DETERMINED) return@mapNotNull null
            ProductPermissionStatus(permission, entry.status == PermissionAuthorizationStatus.AUTHORIZED)
        }

    private suspend fun canonicalEntries(productId: ProductId): List<PermissionAuthorizationEntry> {
        val runtime = runtime()
        val imports = dao.getAllByProduct(productId).mapNotNull { row ->
            // The prototype grant was retired; let the current host ask again.
            if (row.permissionType == ProductPermission.RemotePermission.JamPeersAccess.TYPE_NAME) return@mapNotNull null
            PermissionAuthorizationEntry(
                ProductPermission.fromLocal(row.permissionType, row.permissionKey).canonicalRequest(),
                if (row.granted) PermissionAuthorizationStatus.AUTHORIZED else PermissionAuthorizationStatus.DENIED,
            )
        }
        return if (imports.isEmpty()) runtime.permissionAuthorizations(productId)
        else runtime.importPermissionAuthorizations(productId, imports)
    }

    private fun List<PermissionAuthorizationEntry>.status(request: PermissionAuthorizationRequest): PermissionAuthorizationStatus? =
        firstOrNull { it.request == request }?.status?.takeUnless { it == PermissionAuthorizationStatus.NOT_DETERMINED }

    override fun observeAllByProduct(productId: ProductId): Flow<List<ProductPermissionStatus>> =
        combine(dao.observeAllByProduct(productId), changes.observe(productId)) { _, _ -> getAllByProduct(productId) }

    override fun observeHasAnyPermissionRequested(productId: ProductId): Flow<Boolean> =
        combine(dao.observeAllByProduct(productId), changes.observe(productId)) { _, _ ->
            canonicalEntries(productId).any { it.status != PermissionAuthorizationStatus.NOT_DETERMINED }
        }

    override suspend fun revokeAllByProduct(productId: ProductId) {
        val entries = canonicalEntries(productId)
        val runtime = runtime()
        for (entry in entries) {
            if (entry.status == PermissionAuthorizationStatus.NOT_DETERMINED) continue
            if (entry.request is PermissionAuthorizationRequest.Calling) {
                runtime.setPermissionAuthorizationStatus(productId, entry.request, PermissionAuthorizationStatus.DENIED)
            } else {
                entry.request.legacyPermission()?.let { revoke(productId, it) }
            }
        }
    }
}
