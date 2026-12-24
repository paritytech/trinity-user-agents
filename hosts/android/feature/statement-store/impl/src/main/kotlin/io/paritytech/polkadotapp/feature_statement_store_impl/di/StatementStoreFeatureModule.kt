package io.paritytech.polkadotapp.feature_statement_store_impl.di

import dagger.Binds
import dagger.Module
import dagger.hilt.InstallIn
import dagger.hilt.components.SingletonComponent
import dagger.multibindings.IntoMap
import io.paritytech.polkadotapp.feature_statement_store_api.data.StatementRequestDecoder
import io.paritytech.polkadotapp.feature_statement_store_api.data.StatementStoreService
import io.paritytech.polkadotapp.feature_statement_store_api.data.encryption.CommunicationEncryption
import io.paritytech.polkadotapp.feature_statement_store_api.domain.CommunicationSessionCreator
import io.paritytech.polkadotapp.feature_statement_store_api.domain.OneShotSessionRequestPublisher
import io.paritytech.polkadotapp.feature_statement_store_api.domain.StatementStoreMessageProver
import io.paritytech.polkadotapp.feature_statement_store_api.domain.StatementStorePeer
import io.paritytech.polkadotapp.feature_statement_store_api.domain.notificationAllocator.NotificationStatementAccountAllocator
import io.paritytech.polkadotapp.feature_statement_store_api.domain.notificationAllocator.NotificationStatementMaxSizeProvider
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlotAllocator
import io.paritytech.polkadotapp.feature_statement_store_impl.data.RealStatementRequestDecoder
import io.paritytech.polkadotapp.feature_statement_store_impl.data.RealStatementStorePeer
import io.paritytech.polkadotapp.feature_statement_store_impl.data.RealStatementStoreService
import io.paritytech.polkadotapp.feature_statement_store_impl.data.StatementSubscriptionTracker
import io.paritytech.polkadotapp.feature_statement_store_impl.data.encryption.CommunicationEncryptionFactory
import io.paritytech.polkadotapp.feature_statement_store_impl.data.repository.NotificationSlotRepository
import io.paritytech.polkadotapp.feature_statement_store_impl.data.repository.RealNotificationSlotRepository
import io.paritytech.polkadotapp.feature_statement_store_impl.data.repository.RealStatementStoreSlotAllocationRepository
import io.paritytech.polkadotapp.feature_statement_store_impl.data.repository.RealStatementStoreSlotRepository
import io.paritytech.polkadotapp.feature_statement_store_impl.data.repository.StatementStoreSlotAllocationRepository
import io.paritytech.polkadotapp.feature_statement_store_impl.data.repository.StatementStoreSlotRepository
import io.paritytech.polkadotapp.feature_statement_store_impl.data.signer.origins.RealStatementStoreOrigins
import io.paritytech.polkadotapp.feature_statement_store_impl.data.signer.origins.StatementStoreOrigins
import io.paritytech.polkadotapp.feature_statement_store_impl.domain.RealStatementStoreMessageProverFactory
import io.paritytech.polkadotapp.feature_statement_store_impl.domain.notificationAllocator.NOTIFICATION_SLOT_DOMAIN_ID
import io.paritytech.polkadotapp.feature_statement_store_impl.domain.notificationAllocator.NOTIFICATION_SLOT_POLICY_ID
import io.paritytech.polkadotapp.feature_statement_store_impl.domain.notificationAllocator.NotificationAllowanceOracle
import io.paritytech.polkadotapp.feature_statement_store_impl.domain.notificationAllocator.NotificationSlotSubmissionPolicy
import io.paritytech.polkadotapp.feature_statement_store_impl.domain.notificationAllocator.RealNotificationStatementAccountAllocator
import io.paritytech.polkadotapp.feature_statement_store_impl.domain.notificationAllocator.RealNotificationStatementMaxSizeProvider
import io.paritytech.polkadotapp.feature_statement_store_impl.domain.sessions.CommunicationSessionCreatorFactory
import io.paritytech.polkadotapp.feature_statement_store_impl.domain.sessions.RealOneShotSessionRequestPublisher
import io.paritytech.polkadotapp.feature_statement_store_impl.domain.sessions.codec.IncomingTopicsProvider
import io.paritytech.polkadotapp.feature_statement_store_impl.domain.sessions.codec.RealIncomingTopicsProviderFactory
import io.paritytech.polkadotapp.feature_statement_store_impl.domain.slotAllocator.CurrentPeriodProvider
import io.paritytech.polkadotapp.feature_statement_store_impl.domain.slotAllocator.RealCurrentPeriodProvider
import io.paritytech.polkadotapp.feature_statement_store_impl.domain.slotAllocator.RealStatementStoreSlotAllocator
import io.paritytech.polkadotapp.feature_statement_store_impl.domain.slotAllocator.RealStatementStoreSlotRenewer
import io.paritytech.polkadotapp.feature_statement_store_impl.domain.slotAllocator.StatementStoreSlotRenewer
import io.paritytech.polkadotapp.feature_transactions.api.domain.durable.AsyncDurableSubmissionPolicy
import io.paritytech.polkadotapp.feature_transactions.api.domain.durable.SubmissionPolicyKey
import io.paritytech.polkadotapp.feature_transactions.api.domain.durable.TxCompletionOracle
import io.paritytech.polkadotapp.feature_transactions.api.domain.durable.TxDomainKey
import javax.inject.Singleton

@Module
@InstallIn(SingletonComponent::class)
interface StatementStoreFeatureApiModule {
    @Binds
    fun bindStatementStoreMessageProverFactory(impl: RealStatementStoreMessageProverFactory): StatementStoreMessageProver.Factory

    @Binds
    fun bindCommunicationSessionCreatorFactory(impl: CommunicationSessionCreatorFactory): CommunicationSessionCreator.Factory

    @Binds
    fun bindOneShotSessionRequestPublisher(impl: RealOneShotSessionRequestPublisher): OneShotSessionRequestPublisher

    @Binds
    @Singleton
    fun bindStatementStoreService(impl: RealStatementStoreService): StatementStoreService

    @Binds
    fun bindStatementStorePeer(impl: RealStatementStorePeer): StatementStorePeer

    @Binds
    fun bindStatementSubscriptionTracker(impl: RealStatementStorePeer): StatementSubscriptionTracker

    @Binds
    @Singleton
    fun bindCommunicationEncryptionFactory(impl: CommunicationEncryptionFactory): CommunicationEncryption.Factory

    @Binds
    fun bindStatementStoreSlotAllocator(impl: RealStatementStoreSlotAllocator): StatementStoreSlotAllocator

    @Binds
    @Singleton
    fun bindStatementStoreSlotRepository(impl: RealStatementStoreSlotRepository): StatementStoreSlotRepository

    @Binds
    @Singleton
    fun bindStatementStoreSlotAllocationRepository(impl: RealStatementStoreSlotAllocationRepository): StatementStoreSlotAllocationRepository

    @Binds
    fun bindStatementStoreSlotRenewer(impl: RealStatementStoreSlotRenewer): StatementStoreSlotRenewer

    @Binds
    @Singleton
    fun bindCurrentPeriodProvider(impl: RealCurrentPeriodProvider): CurrentPeriodProvider

    @Binds
    fun bindStatementStoreOrigins(impl: RealStatementStoreOrigins): StatementStoreOrigins

    @Binds
    fun bindStatementRequestDecoder(impl: RealStatementRequestDecoder): StatementRequestDecoder

    @Binds
    fun bindIncomingTopicsProviderFactory(impl: RealIncomingTopicsProviderFactory): IncomingTopicsProvider.Factory

    @Binds
    fun bindNotificationStatementAccountAllocator(impl: RealNotificationStatementAccountAllocator): NotificationStatementAccountAllocator

    @Binds
    fun bindNotificationStatementMaxSizeProvider(impl: RealNotificationStatementMaxSizeProvider): NotificationStatementMaxSizeProvider

    @Binds
    @Singleton
    fun bindNotificationSlotRepository(impl: RealNotificationSlotRepository): NotificationSlotRepository

    @Binds
    @IntoMap
    @SubmissionPolicyKey(NOTIFICATION_SLOT_POLICY_ID)
    fun bindNotificationSlotSubmissionPolicy(impl: NotificationSlotSubmissionPolicy): AsyncDurableSubmissionPolicy

    @Binds
    @IntoMap
    @TxDomainKey(NOTIFICATION_SLOT_DOMAIN_ID)
    fun bindNotificationAllowanceOracle(impl: NotificationAllowanceOracle): TxCompletionOracle
}
