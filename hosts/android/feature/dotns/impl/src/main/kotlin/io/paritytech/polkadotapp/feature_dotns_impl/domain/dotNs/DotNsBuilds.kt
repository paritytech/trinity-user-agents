package io.paritytech.polkadotapp.feature_dotns_impl.domain.dotNs

import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsName
import io.paritytech.polkadotapp.feature_dotns_impl.data.storage.DotNsContentStorage
import io.paritytech.polkadotapp.feature_dotns_impl.data.storage.DotNsNameStorage
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import java.io.File
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
internal class DotNsBuilds @Inject constructor(
    private val nameStorage: DotNsNameStorage,
    private val contentStorage: DotNsContentStorage,
) {
    private val lock = Mutex()

    fun served(dotNsName: DotNsName): DotNsNameVersion? = nameStorage.get(dotNsName)?.served

    fun servedDirectory(dotNsName: DotNsName): File? {
        return served(dotNsName)?.contentHash?.let(contentStorage::getContentDirectory)
    }

    suspend fun changeServed(dotNsName: DotNsName, change: (DotNsNameVersion) -> DotNsNameVersion) = lock.withLock {
        val storedName = nameStorage.get(dotNsName)
            ?: StoredDotNsName(served = DotNsNameVersion(contentHash = null, records = emptyMap()))

        nameStorage.putAll(mapOf(dotNsName to storedName.copy(served = change(storedName.served))))
    }

    suspend fun clear() {
        nameStorage.clear()
        contentStorage.deleteAll()
    }
}
