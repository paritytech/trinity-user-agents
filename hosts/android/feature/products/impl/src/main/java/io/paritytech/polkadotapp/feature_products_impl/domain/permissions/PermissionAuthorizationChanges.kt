package io.paritytech.polkadotapp.feature_products_impl.domain.permissions

import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.update
import uniffi.truapi.ProductId
import javax.inject.Inject
import javax.inject.Singleton

/** Process callback fanout, independent of the runtime/repository dependency graph. */
@Singleton
class PermissionAuthorizationChanges @Inject constructor() {
    private val revisions = MutableStateFlow<Map<String, Long>>(emptyMap())

    fun changed(productId: ProductId) {
        val id = productId.permissionSubtreeKey()
        revisions.update { it + (id to ((it[id] ?: 0L) + 1L)) }
    }

    fun revision(productId: ProductId): Long = revisions.value[productId.permissionSubtreeKey()] ?: 0L

    fun observe(productId: ProductId): Flow<Long> {
        val id = productId.permissionSubtreeKey()
        return revisions.map { it[id] ?: 0L }.distinctUntilChanged()
    }
}
