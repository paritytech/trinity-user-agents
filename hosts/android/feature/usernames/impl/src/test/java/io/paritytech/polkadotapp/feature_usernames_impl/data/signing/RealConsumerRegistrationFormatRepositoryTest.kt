package io.paritytech.polkadotapp.feature_usernames_impl.data.signing

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.novasama.substrate_sdk_android.runtime.RuntimeSnapshot
import io.novasama.substrate_sdk_android.runtime.metadata.module.Module
import io.novasama.substrate_sdk_android.runtime.metadata.module.Storage
import io.novasama.substrate_sdk_android.runtime.metadata.module.StorageEntry
import io.paritytech.polkadotapp.chains.multiNetwork.ChainRegistry
import io.paritytech.polkadotapp.chains.multiNetwork.KnownChains
import io.paritytech.polkadotapp.chains.multiNetwork.runtime.RuntimeProvider
import io.paritytech.polkadotapp.chains.util.Modules
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

class RealConsumerRegistrationFormatRepositoryTest {
    private val peopleChainId = "people"

    @Test
    fun `runtime with username storage in Resources signs the username`() = runTest {
        val repository = repositoryWithResourcesStorage("Consumers", "UsernameOwnerOf")

        assertEquals(ConsumerRegistrationFormat.WITH_USERNAME, repository.getFormat().getOrThrow())
    }

    @Test
    fun `runtime without username storage in Resources signs no username`() = runTest {
        val repository = repositoryWithResourcesStorage("Consumers")

        assertEquals(ConsumerRegistrationFormat.WITHOUT_USERNAME, repository.getFormat().getOrThrow())
    }

    private fun repositoryWithResourcesStorage(vararg storageNames: String): RealConsumerRegistrationFormatRepository {
        val storage = mockk<Storage>()
        every { storage[any()] } answers { if (firstArg<String>() in storageNames) mockk<StorageEntry>() else null }
        val resources = mockk<Module> { every { this@mockk.storage } returns storage }
        val runtime = mockk<RuntimeSnapshot> {
            every { metadata.modules } returns mapOf(Modules.RESOURCES to resources)
        }
        val runtimeProvider = mockk<RuntimeProvider> { coEvery { get() } returns runtime }
        val chainRegistry = mockk<ChainRegistry> { coEvery { getRuntimeProvider(peopleChainId) } returns runtimeProvider }
        val knownChains = KnownChains(people = peopleChainId, assetHub = "assetHub", bulletIn = "bulletIn", hydration = null)

        return RealConsumerRegistrationFormatRepository(chainRegistry, knownChains)
    }
}
