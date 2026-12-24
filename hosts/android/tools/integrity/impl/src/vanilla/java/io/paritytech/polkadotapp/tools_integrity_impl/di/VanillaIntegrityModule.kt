package io.paritytech.polkadotapp.tools_integrity_impl.di

import dagger.Module
import dagger.Provides
import dagger.hilt.InstallIn
import dagger.hilt.components.SingletonComponent
import io.paritytech.polkadotapp.tools_integrity_impl.data.integrity.IntegrityParamsInjector
import io.paritytech.polkadotapp.tools_integrity_impl.data.integrity.KeyAttestationParamsInjector

@Module
@InstallIn(SingletonComponent::class)
object VanillaIntegrityModule {
    @Provides
    fun provideIntegrityParamsInjectors(
        keyAttestationInjector: KeyAttestationParamsInjector,
    ): List<@JvmSuppressWildcards IntegrityParamsInjector> = listOf(keyAttestationInjector)
}
