package io.paritytech.polkadotapp.feature_device_sync_impl.data.activeInstallation

import io.paritytech.polkadotapp.common.data.encryption.MessageEncryption
import io.paritytech.polkadotapp.common.data.encryption.chaCha20Poly1305
import io.paritytech.polkadotapp.common.domain.model.AeadKey
import io.paritytech.polkadotapp.common.domain.model.DataByteArray
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallation
import io.paritytech.polkadotapp.feature_statement_store_api.data.Statement
import io.paritytech.polkadotapp.feature_statement_store_api.data.StatementStoreService
import io.paritytech.polkadotapp.feature_statement_store_api.data.StatementsPage
import io.paritytech.polkadotapp.feature_statement_store_api.data.TopicFilter
import io.paritytech.polkadotapp.feature_statement_store_api.domain.StatementStoreMessageProver
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.StatementExpiry
import io.paritytech.polkadotapp.feature_statement_store_api.domain.prepareSignedStatement
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map
import javax.inject.Inject

class ActiveInstallationRecordsPage(
    val records: List<ActiveInstallation>,
    val hasUnreadableRecords: Boolean,
    val isComplete: Boolean,
)

interface ActiveInstallationRecordRepository {
    fun subscribeRecords(topic: DataByteArray, key: AeadKey): Flow<Result<ActiveInstallationRecordsPage>>

    suspend fun publishRecord(installation: ActiveInstallation, topic: DataByteArray, key: AeadKey): Result<Unit>
}

class RealActiveInstallationRecordRepository @Inject constructor(
    private val statementStoreService: StatementStoreService,
    private val proverFactory: StatementStoreMessageProver.Factory,
    private val accountRepository: AccountRepository,
    private val codec: ActiveInstallationRecordCodec,
) : ActiveInstallationRecordRepository {
    override fun subscribeRecords(topic: DataByteArray, key: AeadKey): Flow<Result<ActiveInstallationRecordsPage>> {
        val filter = TopicFilter.MatchAll(listOf(topic.value))
        val encryption = MessageEncryption.chaCha20Poly1305(key)

        return statementStoreService.subscribeStatements(filter).map { pageResult ->
            pageResult.map { page -> page.toRecordsPage(encryption) }
        }
    }

    override suspend fun publishRecord(installation: ActiveInstallation, topic: DataByteArray, key: AeadKey): Result<Unit> {
        val body = Statement.Body(
            channel = topic.value,
            expiry = StatementExpiry.createForCurrentTimestamp(),
            topic1 = topic.value,
            data = MessageEncryption.chaCha20Poly1305(key).encrypt(codec.encode(installation)),
        )

        return runCancellableCatching {
            val prover = proverFactory.createKeyPairProver(accountRepository.getWalletAccount())
            prover.prepareSignedStatement(body)
        }.flatMap { statementStoreService.submitStatement(it) }
    }

    private fun StatementsPage.toRecordsPage(encryption: MessageEncryption): ActiveInstallationRecordsPage {
        val opened = statements.map { open(it.body.data, encryption) }

        return ActiveInstallationRecordsPage(
            records = opened.filterNotNull(),
            hasUnreadableRecords = opened.any { it == null },
            isComplete = isComplete,
        )
    }

    private fun open(sealed: ByteArray, encryption: MessageEncryption): ActiveInstallation? {
        val encoded = runCatching { encryption.decrypt(sealed) }.getOrNull() ?: return null

        return codec.decode(encoded)
    }
}
