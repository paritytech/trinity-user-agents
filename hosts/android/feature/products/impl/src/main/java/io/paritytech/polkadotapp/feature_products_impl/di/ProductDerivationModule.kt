package io.paritytech.polkadotapp.feature_products_impl.di

import dagger.Module
import dagger.Provides
import dagger.hilt.InstallIn
import dagger.hilt.components.SingletonComponent
import dagger.multibindings.IntoMap
import io.paritytech.polkadotapp.feature_account_api.di.AccountPurposeKey
import io.paritytech.polkadotapp.feature_account_api.domain.derivation.AccountDerivationProvider
import io.paritytech.polkadotapp.feature_account_api.domain.derivation.DerivationIndex32
import io.paritytech.polkadotapp.feature_account_api.domain.derivation.RingVrfDerivationProvider
import io.paritytech.polkadotapp.feature_account_api.domain.model.MetaAccount
import io.paritytech.polkadotapp.feature_chats_api.domain.derivation.ChatProductSubtreeProvider
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsTldProvider
import io.paritytech.polkadotapp.feature_dotns_api.domain.getTldRetrying
import io.paritytech.polkadotapp.feature_products_api.model.derivation.ReservedProductIds
import io.paritytech.polkadotapp.feature_products_impl.domain.derivation.ReservedChatProductSubtreeProvider
import io.paritytech.polkadotapp.feature_products_impl.domain.derivation.ReservedProductAccountDerivationProvider
import io.paritytech.polkadotapp.feature_products_impl.domain.derivation.ReservedRingVrfDerivationProvider
import uniffi.truapi.ProductId
import uniffi.truapi.Stack

private val FULL_PERSONHOOD_INDEX = DerivationIndex32.fromUInt(0u)
private val LIGHT_PERSONHOOD_INDEX = DerivationIndex32.fromUInt(1u)

@Module
@InstallIn(SingletonComponent::class)
internal object ProductDerivationModule {
    @Provides
    @IntoMap
    @AccountPurposeKey(MetaAccount.Purpose.WALLET)
    fun provideWalletAccountDerivation(stack: Stack?): AccountDerivationProvider {
        return ReservedProductAccountDerivationProvider { requireStackNamed(ReservedProductIds.personhood(stack)) }
    }

    @Provides
    @IntoMap
    @AccountPurposeKey(MetaAccount.Purpose.DEPOSIT)
    fun provideDepositAccountDerivation(dotNsTldProvider: DotNsTldProvider): AccountDerivationProvider {
        return ReservedProductAccountDerivationProvider { ReservedProductIds.funding(dotNsTldProvider.getTldRetrying()) }
    }

    @Provides
    @IntoMap
    @AccountPurposeKey(MetaAccount.Purpose.CANDIDATE)
    fun provideCandidateAccountDerivation(stack: Stack?): AccountDerivationProvider {
        return ReservedProductAccountDerivationProvider { requireStackNamed(ReservedProductIds.game(stack)) }
    }

    @Provides
    @IntoMap
    @AccountPurposeKey(MetaAccount.Purpose.CANDIDATE)
    fun provideFullPersonhoodRingVrfDerivation(stack: Stack?): RingVrfDerivationProvider {
        return ReservedRingVrfDerivationProvider({ requireStackNamed(ReservedProductIds.personhood(stack)) }, FULL_PERSONHOOD_INDEX)
    }

    @Provides
    @IntoMap
    @AccountPurposeKey(MetaAccount.Purpose.WALLET)
    fun provideLightPersonhoodRingVrfDerivation(stack: Stack?): RingVrfDerivationProvider {
        return ReservedRingVrfDerivationProvider({ requireStackNamed(ReservedProductIds.personhood(stack)) }, LIGHT_PERSONHOOD_INDEX)
    }

    @Provides
    fun provideChatProductSubtree(dotNsTldProvider: DotNsTldProvider): ChatProductSubtreeProvider {
        return ReservedChatProductSubtreeProvider(dotNsTldProvider)
    }
}

// A missing stack stays missing for the life of the process, so the derivation fails rather than waits.
private fun requireStackNamed(productId: ProductId?): ProductId =
    checkNotNull(productId) { "The stack is not open or names no such reserved product" }
