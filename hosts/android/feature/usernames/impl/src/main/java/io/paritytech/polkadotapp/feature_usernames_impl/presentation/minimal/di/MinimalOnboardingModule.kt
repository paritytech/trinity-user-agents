package io.paritytech.polkadotapp.feature_usernames_impl.presentation.minimal.di

import dagger.Binds
import dagger.Module
import dagger.hilt.InstallIn
import dagger.hilt.android.components.ViewModelComponent
import dagger.hilt.android.scopes.ViewModelScoped
import io.paritytech.polkadotapp.feature_usernames_impl.domain.minimalOnboarding.MinimalOnboardingInteractor
import io.paritytech.polkadotapp.feature_usernames_impl.domain.minimalOnboarding.RealMinimalOnboardingInteractor

@Module
@InstallIn(ViewModelComponent::class)
interface MinimalOnboardingModule {
    @Binds
    @ViewModelScoped
    fun bindInteractor(impl: RealMinimalOnboardingInteractor): MinimalOnboardingInteractor
}
