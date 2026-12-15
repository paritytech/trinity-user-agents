package io.paritytech.polkadotapp.feature_device_sync_impl.di

import dagger.Binds
import dagger.Module
import dagger.Provides
import dagger.hilt.InstallIn
import dagger.hilt.components.SingletonComponent
import dagger.multibindings.IntoSet
import io.paritytech.polkadotapp.common.presentation.AppInitializer
import io.paritytech.polkadotapp.feature_device_sync_api.domain.DeviceSyncCoordinator
import io.paritytech.polkadotapp.feature_device_sync_api.domain.SiblingFileFetcher
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallationManager
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallationStateProvider
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferReceiverCoordinator
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferRequestListener
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferRequestPublisher
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferSenderCoordinator
import io.paritytech.polkadotapp.feature_device_sync_impl.data.activeInstallation.ActiveInstallationRecordRepository
import io.paritytech.polkadotapp.feature_device_sync_impl.data.activeInstallation.RealActiveInstallationRecordRepository
import io.paritytech.polkadotapp.feature_device_sync_impl.data.device.DeviceInfoProvider
import io.paritytech.polkadotapp.feature_device_sync_impl.data.device.RealDeviceInfoProvider
import io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.DeviceTransferProcessedRequestStorage
import io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.DeviceTransferRequestRepository
import io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.RealDeviceTransferProcessedRequestStorage
import io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.RealDeviceTransferRequestRepository
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.RealDeviceSyncCoordinator
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.activeInstallation.RealActiveInstallationManager
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.activeInstallation.RealActiveInstallationStateProvider
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.ChatStateEntityCollector
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.CoinageStateEntityCollector
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.ContactEntityCollector
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.DeviceEntityCollector
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.MessageEntityCollector
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SeenStateEntityCollector
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SyncEntityCollector
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.fileTransfer.RealSiblingFileFetcher
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.fileTransfer.RealSyncFileLocator
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.fileTransfer.SyncFileLocator
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.DeviceTransferSeedProvider
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.RealDeviceTransferSeedProvider
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.coordinator.RealDeviceTransferReceiverCoordinator
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.coordinator.RealDeviceTransferSenderCoordinator
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.discovery.RealDeviceTransferRequestListener
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.discovery.RealDeviceTransferRequestPublisher
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.initialization.ActiveInstallationInitializer
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.initialization.ActiveInstallationOnlyInitializers
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.initialization.DeviceSyncInitializer

@Module
@InstallIn(SingletonComponent::class)
internal interface DeviceSyncModule {
    @Binds
    fun bindDeviceSyncCoordinator(impl: RealDeviceSyncCoordinator): DeviceSyncCoordinator

    @Binds
    fun bindSiblingFileFetcher(impl: RealSiblingFileFetcher): SiblingFileFetcher

    @Binds
    fun bindSyncFileLocator(impl: RealSyncFileLocator): SyncFileLocator

    @Binds
    fun bindActiveInstallationManager(impl: RealActiveInstallationManager): ActiveInstallationManager

    @Binds
    fun bindActiveInstallationStateProvider(impl: RealActiveInstallationStateProvider): ActiveInstallationStateProvider

    @Binds
    fun bindActiveInstallationRecordRepository(
        impl: RealActiveInstallationRecordRepository
    ): ActiveInstallationRecordRepository

    @Binds
    fun bindDeviceTransferSeedProvider(
        impl: RealDeviceTransferSeedProvider
    ): DeviceTransferSeedProvider

    @Binds
    fun bindDeviceInfoProvider(impl: RealDeviceInfoProvider): DeviceInfoProvider

    @Binds
    fun bindDeviceTransferRequestRepository(impl: RealDeviceTransferRequestRepository): DeviceTransferRequestRepository

    @Binds
    fun bindDeviceTransferProcessedRequestStorage(
        impl: RealDeviceTransferProcessedRequestStorage
    ): DeviceTransferProcessedRequestStorage

    @Binds
    fun bindDeviceTransferRequestListener(impl: RealDeviceTransferRequestListener): DeviceTransferRequestListener

    @Binds
    fun bindDeviceTransferRequestPublisher(impl: RealDeviceTransferRequestPublisher): DeviceTransferRequestPublisher

    @Binds
    fun bindDeviceTransferReceiverCoordinator(impl: RealDeviceTransferReceiverCoordinator): DeviceTransferReceiverCoordinator

    @Binds
    fun bindDeviceTransferSenderCoordinator(impl: RealDeviceTransferSenderCoordinator): DeviceTransferSenderCoordinator

    @Binds
    @IntoSet
    fun bindInitializer(impl: DeviceSyncInitializer): AppInitializer

    @Binds
    @IntoSet
    fun bindActiveInstallationInitializer(impl: ActiveInstallationInitializer): AppInitializer

    @Binds
    @IntoSet
    fun bindActiveInstallationOnlyInitializers(impl: ActiveInstallationOnlyInitializers): AppInitializer

    companion object {
        @Provides
        fun provideSyncEntityCollectors(
            deviceCollector: DeviceEntityCollector,
            contactCollector: ContactEntityCollector,
            chatStateCollector: ChatStateEntityCollector,
            messageCollector: MessageEntityCollector,
            seenStateCollector: SeenStateEntityCollector,
            coinageStateCollector: CoinageStateEntityCollector,
        ): List<@JvmSuppressWildcards SyncEntityCollector> = listOf(
            deviceCollector,
            contactCollector,
            chatStateCollector,
            messageCollector,
            seenStateCollector,
            coinageStateCollector,
        )
    }
}
