package io.paritytech.polkadotapp.tools_passkeys_impl.di

import androidx.credentials.CredentialManager
import com.google.android.gms.fido.Fido
import com.google.android.gms.fido.fido2.Fido2ApiClient
import dagger.Binds
import dagger.Module
import dagger.Provides
import dagger.hilt.InstallIn
import dagger.hilt.components.SingletonComponent
import io.paritytech.polkadotapp.common.presentation.resources.ContextManager
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeysService
import io.paritytech.polkadotapp.tools_passkeys_impl.BuildConfig
import io.paritytech.polkadotapp.tools_passkeys_impl.data.createAttestationCbor
import io.paritytech.polkadotapp.tools_passkeys_impl.domain.PasskeysConfig
import io.paritytech.polkadotapp.tools_passkeys_impl.domain.RealPasskeysService
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.cbor.Cbor
import javax.inject.Qualifier
import javax.inject.Singleton

@Qualifier
@Retention(AnnotationRetention.BINARY)
internal annotation class AttestationCbor

@Module
@InstallIn(SingletonComponent::class)
internal interface PasskeysModule {
    companion object {
        @Provides
        fun providePasskeysConfig(): PasskeysConfig = PasskeysConfig(rpId = BuildConfig.PASSKEY_RP_ID)

        @OptIn(ExperimentalSerializationApi::class)
        @Provides
        @Singleton
        @AttestationCbor
        fun provideAttestationCbor(): Cbor = createAttestationCbor()

        @Provides
        @Singleton
        fun provideCredentialManager(contextManager: ContextManager): CredentialManager {
            return CredentialManager.create(contextManager.applicationContext)
        }

        @Provides
        @Singleton
        fun provideFido2ApiClient(contextManager: ContextManager): Fido2ApiClient {
            return Fido.getFido2ApiClient(contextManager.applicationContext)
        }
    }

    @Binds
    fun bindPasskeysService(impl: RealPasskeysService): PasskeysService
}
