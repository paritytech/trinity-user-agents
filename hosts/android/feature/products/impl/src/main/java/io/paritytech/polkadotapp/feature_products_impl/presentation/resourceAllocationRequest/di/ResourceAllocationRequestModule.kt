package io.paritytech.polkadotapp.feature_products_impl.presentation.resourceAllocationRequest.di

import dagger.Module
import dagger.Provides
import dagger.hilt.InstallIn
import dagger.hilt.android.components.ViewModelComponent
import io.paritytech.polkadotapp.feature_products_impl.domain.resourceAllocationRequest.ResourceAllocationRequestContext
import io.paritytech.polkadotapp.feature_products_impl.domain.resourceAllocationRequest.ResourceAllocationRequestPrompts

@Module
@InstallIn(ViewModelComponent::class)
class ResourceAllocationRequestModule {
    @Provides
    fun provideResourceAllocationRequestContext(
        prompts: ResourceAllocationRequestPrompts,
    ): ResourceAllocationRequestContext {
        return requireNotNull(prompts.current) {
            "ResourceAllocationRequestContext is not set."
        }
    }
}
