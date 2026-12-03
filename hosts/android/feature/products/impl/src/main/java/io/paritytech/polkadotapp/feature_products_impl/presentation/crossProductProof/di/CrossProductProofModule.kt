package io.paritytech.polkadotapp.feature_products_impl.presentation.crossProductProof.di

import dagger.Module
import dagger.Provides
import dagger.hilt.InstallIn
import dagger.hilt.android.components.ViewModelComponent
import io.paritytech.polkadotapp.feature_products_impl.domain.crossProductProof.CrossProductProofContext
import io.paritytech.polkadotapp.feature_products_impl.domain.crossProductProof.CrossProductProofPrompts

@Module
@InstallIn(ViewModelComponent::class)
class CrossProductProofModule {
    @Provides
    fun provideCrossProductProofContext(
        prompts: CrossProductProofPrompts,
    ): CrossProductProofContext {
        return requireNotNull(prompts.current) {
            "CrossProductProofContext is not set."
        }
    }
}
