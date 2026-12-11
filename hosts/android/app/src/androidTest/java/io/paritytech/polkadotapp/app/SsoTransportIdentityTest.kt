package io.paritytech.polkadotapp.app

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.novasama.substrate_sdk_android.encrypt.EncryptionType
import io.novasama.substrate_sdk_android.encrypt.mnemonic.MnemonicCreator
import io.parity.truapi.HostBridge
import io.parity.truapi.HostCoreStorage
import io.parity.truapi.HostStorage
import io.parity.truapi.TrUAPIHostRuntime
import io.paritytech.polkadotapp.common.utils.X25519KeyGenerator
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_account_api.data.storage.accountSecrets.AccountSecretsStorage
import io.paritytech.polkadotapp.feature_account_impl.data.storage.accountSecrets.RealAccountSecretsFactory
import io.paritytech.polkadotapp.feature_account_impl.domain.usecase.RealSharedSecretDerivationUseCase
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsTld
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsTldProvider
import io.paritytech.polkadotapp.feature_products_api.model.derivation.ReservedProductIds
import io.paritytech.polkadotapp.feature_products_impl.domain.derivation.ReservedProductAccountDerivationProvider
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIStack
import io.paritytech.polkadotapp.feature_sso_impl.data.encryption.SsoDerivationDomains
import kotlinx.coroutines.runBlocking
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.truapi.HostDevicePermissionRequest
import uniffi.truapi.HostFeatureSupportedRequest
import uniffi.truapi.HostRuntimeConfig
import uniffi.truapi.PermissionDecision
import uniffi.truapi.ProductExecutionConfig
import uniffi.truapi.RemotePermission
import kotlin.io.path.createTempDirectory

// sr25519 needs its native library, so this runs on a device rather than the JVM.
@RunWith(AndroidJUnit4::class)
class SsoTransportIdentityTest {
    private val mnemonic = MnemonicCreator.fromWords(
        "bottom drive obey lake curtain smoke basket hold race lonely fit walk",
    )

    /**
     * Paired hosts hold the statement account and the encryption key the app answered their pairing with.
     * The core refuses to answer for a transport whose keys are not the active wallet's own, so a derivation
     * that drifts on either side would leave every existing pairing unanswered.
     */
    @Test
    fun theCoreAcceptsTheKeysTheAppAnswersPairedHostsWith() = runBlocking<Unit> {
        val walletAccountPath = ReservedProductAccountDerivationProvider(tldProvider, ReservedProductIds::personhood)
            .provideDerivationPath()
        val statementAccountId = RealAccountSecretsFactory()
            .create(mnemonic, EncryptionType.SR25519, walletAccountPath)
            .substrateKeyPair.publicKey
        val encryptionPublicKey = RealSharedSecretDerivationUseCase(secretsStorage, X25519KeyGenerator(), accounts)
            .deriveForDomain(SsoDerivationDomains.SSO_DERIVATION_DOMAIN)
            .publicKey.bytes.value

        coreRuntime().use { runtime ->
            runtime.openSsoService(statementAccountId, encryptionPublicKey)
        }
    }

    private fun coreRuntime(): TrUAPIHostRuntime {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        return TrUAPIHostRuntime(
            InertHostBridge,
            HostRuntimeConfig(
                hostName = "Instrumented test host",
                stack = TrUAPIStack.bundled(context),
                databaseDirectory = createTempDirectory(context.cacheDir.toPath(), "truapi").toString(),
                localSessionSecret = mnemonic.entropy,
            ),
        )
    }

    // On a device mockk hands a suspend function's Result back wrapped twice, so this double is written by hand.
    private val tldProvider = object : DotNsTldProvider {
        private val tld = requireNotNull(DotNsTld.parse(DEBUG_STACK_TLD))

        override fun currentTldOrNull() = tld

        override suspend fun getTld() = Result.success(tld)
    }

    private val accounts: AccountRepository = mockk {
        coEvery { getWalletAccount() } returns mockk { every { id } returns WALLET_META_ID }
    }

    private val secretsStorage: AccountSecretsStorage = mockk {
        coEvery { getMetaAccountPassphrase(WALLET_META_ID) } returns mnemonic
    }

    private object InertHostBridge : HostBridge {
        override val storage = object : HostStorage {
            override suspend fun read(key: String): ByteArray? = null
            override suspend fun write(key: String, value: ByteArray) = Unit
            override suspend fun clear(key: String) = Unit
            override suspend fun keys(prefix: String): List<String> = emptyList()
        }

        override val coreStorage = object : HostCoreStorage {
            override suspend fun read(key: ByteArray): ByteArray? = null
            override suspend fun write(key: ByteArray, value: ByteArray) = Unit
            override suspend fun clear(key: ByteArray) = Unit
        }

        override suspend fun navigateTo(url: String) = Unit

        override suspend fun devicePermission(
            product: ProductExecutionConfig,
            request: HostDevicePermissionRequest,
        ) = PermissionDecision.DENY

        override suspend fun remotePermission(
            product: ProductExecutionConfig,
            request: RemotePermission,
        ) = PermissionDecision.DENY

        override suspend fun featureSupported(request: HostFeatureSupportedRequest) = false
    }

    private companion object {
        const val WALLET_META_ID = 1L

        // The TLD of previewnet, the stack `stacks/preview.build.json` makes debug builds bundle.
        const val DEBUG_STACK_TLD = "testnet"
    }
}
