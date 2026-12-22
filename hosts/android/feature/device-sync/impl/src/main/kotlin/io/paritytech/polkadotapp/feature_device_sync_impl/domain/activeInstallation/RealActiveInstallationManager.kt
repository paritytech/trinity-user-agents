package io.paritytech.polkadotapp.feature_device_sync_impl.domain.activeInstallation

import io.paritytech.polkadotapp.common.data.time.TimeProvider
import io.paritytech.polkadotapp.common.domain.model.DataByteArray
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.exponentialRetryDelay
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import io.paritytech.polkadotapp.common.utils.progressStallReport.markRegion
import io.paritytech.polkadotapp.common.utils.retryUntilSuccess
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_coinage_api.data.installation.CoinageCurrentInstallationRepository
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallation
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallationManager
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.InstallationStatus
import io.paritytech.polkadotapp.feature_device_sync_impl.data.activeInstallation.ActiveInstallationRecordRepository
import io.paritytech.polkadotapp.feature_device_sync_impl.data.activeInstallation.ActiveInstallationRecordsPage
import io.paritytech.polkadotapp.feature_device_sync_impl.data.activeInstallation.InstallationStatusStorage
import io.paritytech.polkadotapp.feature_device_sync_impl.data.device.DeviceInfoProvider
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.DeviceTransferSeed
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.DeviceTransferSeedProvider
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import timber.log.Timber
import javax.inject.Inject
import javax.inject.Singleton
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlin.time.Instant
import io.paritytech.polkadotapp.common.R as RCommon

@Singleton
class RealActiveInstallationManager @Inject constructor(
    private val seedProvider: DeviceTransferSeedProvider,
    private val currentInstallationRepository: CoinageCurrentInstallationRepository,
    private val recordRepository: ActiveInstallationRecordRepository,
    private val deviceInfoProvider: DeviceInfoProvider,
    private val timeProvider: TimeProvider,
    private val dispatchers: CoroutineDispatchers,
    private val statusStorage: InstallationStatusStorage,
) : ActiveInstallationManager {
    private val mutableStatus = MutableStateFlow(statusStorage.getStatus() ?: InstallationStatus.Unknown)
    override val status: StateFlow<InstallationStatus> = mutableStatus.asStateFlow()

    private val trackingContextMutex = Mutex()
    private var trackingContext: TrackingContext? = null

    private val recordsMutex = Mutex()
    private var latestRecord: ActiveInstallation? = null
    private var hasUnreadableRecord = false

    context(diagnostics: StalenessReportCollector)
    override suspend fun activateThisInstallation(): Result<Unit> = withContext(dispatchers.io) {
        diagnostics.markRegion(RCommon.string.device_transfer_stall_activating) {
            getTrackingContext().flatMap { context -> publishOwnRecordWithRetries(context) }
        }
    }

    override fun clearSavedStatus() {
        statusStorage.clear()
    }

    override suspend fun followActiveInstallation() {
        withContext(dispatchers.io) {
            val context = retryUntilSuccess(FOLLOW_RETRY_DELAY) { getTrackingContext() }

            retryUntilSuccess(FOLLOW_RETRY_DELAY) { runCancellableCatching { follow(context) } }
        }
    }

    private suspend fun follow(context: TrackingContext) = coroutineScope {
        var isHistoryLoaded = false

        recordRepository.subscribeRecords(context.seed.activeDeviceTopic, context.seed.activeDeviceKey).collect { pageResult ->
            pageResult
                .onSuccess { page ->
                    ingest(page)

                    if (!isHistoryLoaded && page.isComplete) {
                        isHistoryLoaded = true
                        if (isTopicEmpty()) launch { publishFirstInstallRecord(context) }
                    }

                    if (isHistoryLoaded) evaluate(context.ownInstallationId)
                }
                .onFailure { Timber.w(it, "Failed to read the active installation records") }
        }
    }

    private suspend fun publishFirstInstallRecord(context: TrackingContext) {
        var attempt = 0
        while (isTopicEmpty()) {
            attempt += 1

            publishOwnRecord(context)
                .onSuccess {
                    Timber.i("Published the active installation record: the topic had none")
                    return
                }
                .onFailure { Timber.w(it, "Failed to publish the active installation record, attempt $attempt") }

            delay(FIRST_INSTALL_RETRY_DELAY.delayFor(attempt))
        }
    }

    private suspend fun publishOwnRecordWithRetries(context: TrackingContext): Result<Unit> {
        var attempt = 1
        var result = publishOwnRecord(context)

        while (result.isFailure && attempt < ACTIVATION_ATTEMPTS) {
            result.logFailure("Failed to publish the active installation record, attempt $attempt")
            delay(ACTIVATION_RETRY_DELAY.delayFor(attempt))
            attempt++
            result = publishOwnRecord(context)
        }

        return result
    }

    private suspend fun publishOwnRecord(context: TrackingContext): Result<Unit> {
        val deviceInfo = deviceInfoProvider.current()
        val installation = ActiveInstallation(
            installationId = context.ownInstallationId,
            deviceModel = deviceInfo.model,
            operatingSystem = deviceInfo.operatingSystem,
            activatedAt = Instant.fromEpochMilliseconds(timeProvider.now().toEpochMilliseconds()),
        )

        return recordRepository.publishRecord(installation, context.seed.activeDeviceTopic, context.seed.activeDeviceKey)
            .onSuccess {
                recordsMutex.withLock {
                    remember(installation)
                    updateStatus(context.ownInstallationId)
                }
            }
    }

    private suspend fun ingest(page: ActiveInstallationRecordsPage) = recordsMutex.withLock {
        page.records.forEach(::remember)
        if (page.hasUnreadableRecords) hasUnreadableRecord = true
    }

    private suspend fun isTopicEmpty(): Boolean = recordsMutex.withLock {
        latestRecord == null && !hasUnreadableRecord
    }

    private suspend fun evaluate(ownInstallationId: DataByteArray) = recordsMutex.withLock {
        updateStatus(ownInstallationId)
    }

    private fun remember(installation: ActiveInstallation) {
        latestRecord = latestRecord?.let { maxOf(it, installation, RECORD_ORDER) } ?: installation
    }

    private fun updateStatus(ownInstallationId: DataByteArray) {
        val latest = latestRecord
        val newStatus = when {
            latest == null -> if (hasUnreadableRecord) InstallationStatus.Unreadable else InstallationStatus.Active
            latest.installationId == ownInstallationId -> InstallationStatus.Active
            else -> InstallationStatus.Inactive(latest)
        }

        if (mutableStatus.value != newStatus) {
            Timber.i("Active installation status: $newStatus")
            mutableStatus.value = newStatus
            statusStorage.saveStatus(newStatus)
        }
    }

    private suspend fun getTrackingContext(): Result<TrackingContext> = trackingContextMutex.withLock {
        trackingContext?.let { return@withLock Result.success(it) }

        seedProvider.get()
            .flatMap { seed ->
                runCancellableCatching {
                    TrackingContext(seed, currentInstallationRepository.getOrCreateCurrent().value)
                }
            }
            .onSuccess { trackingContext = it }
    }

    private class TrackingContext(
        val seed: DeviceTransferSeed,
        val ownInstallationId: DataByteArray,
    )

    private companion object {
        const val ACTIVATION_ATTEMPTS = 10
        val ACTIVATION_RETRY_DELAY = exponentialRetryDelay(initialDelay = 1.seconds, maxDelay = 5.minutes)
        val FIRST_INSTALL_RETRY_DELAY = exponentialRetryDelay(initialDelay = 1.seconds, maxDelay = 60.seconds)
        val FOLLOW_RETRY_DELAY = exponentialRetryDelay(initialDelay = 5.seconds, maxDelay = 1.minutes)

        val RECORD_ORDER: Comparator<ActiveInstallation> = compareBy<ActiveInstallation> { it.activatedAt }
            .then(DataByteArray.compareByBytes<ActiveInstallation>(unsigned = true) { it.installationId.value })
            .thenBy { it.deviceModel }
            .thenBy { it.operatingSystem }
    }
}
