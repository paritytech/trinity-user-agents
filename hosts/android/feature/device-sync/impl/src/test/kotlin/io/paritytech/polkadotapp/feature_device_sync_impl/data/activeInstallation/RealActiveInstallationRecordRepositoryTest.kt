package io.paritytech.polkadotapp.feature_device_sync_impl.data.activeInstallation

import io.paritytech.polkadotapp.common.domain.model.AeadKey
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_account_api.domain.model.MetaAccount
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallation
import io.paritytech.polkadotapp.feature_statement_store_api.data.Statement
import io.paritytech.polkadotapp.feature_statement_store_api.data.StatementStoreService
import io.paritytech.polkadotapp.feature_statement_store_api.data.StatementsPage
import io.paritytech.polkadotapp.feature_statement_store_api.data.models.StatementStoreMessageProof
import io.paritytech.polkadotapp.feature_statement_store_api.domain.StatementStoreMessageProver
import io.paritytech.polkadotapp.test_shared.any
import io.paritytech.polkadotapp.test_shared.whenever
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.mockito.Mockito.mock
import kotlin.time.Instant

class RealActiveInstallationRecordRepositoryTest {
    private val topic = ByteArray(32) { 3 }.toDataByteArray()
    private val recordKey = AeadKey.fromDerivedBytes(ByteArray(32) { 4 })
    private val otherKey = AeadKey.fromDerivedBytes(ByteArray(32) { 5 })

    private val statementStoreService = mock(StatementStoreService::class.java)
    private val proverFactory = mock(StatementStoreMessageProver.Factory::class.java)
    private val accountRepository = mock(AccountRepository::class.java)
    private val submittedStatements = mutableListOf<Statement>()

    private val repository = RealActiveInstallationRecordRepository(
        statementStoreService = statementStoreService,
        proverFactory = proverFactory,
        accountRepository = accountRepository,
        codec = ActiveInstallationRecordCodec(),
    )

    @Before
    fun setUp() = runBlocking<Unit> {
        withSigningAccount()
        withStatementSubmissionRecorded()
    }

    @Test
    fun `reads back the record it published`() = runBlocking<Unit> {
        val installation = installation()

        val page = readPublished(installation, sealedWith = recordKey, openedWith = recordKey)

        assertEquals(listOf(installation), page.records)
    }

    @Test
    fun `reports a record sealed with another key as unreadable`() = runBlocking<Unit> {
        val page = readPublished(installation(), sealedWith = otherKey, openedWith = recordKey)

        assertTrue(page.hasUnreadableRecords)
    }

    private suspend fun readPublished(
        installation: ActiveInstallation,
        sealedWith: AeadKey,
        openedWith: AeadKey,
    ): ActiveInstallationRecordsPage {
        repository.publishRecord(installation, topic, sealedWith).getOrThrow()
        withStatementsOnTopic(submittedStatements.single())

        return repository.subscribeRecords(topic, openedWith).first().getOrThrow()
    }

    private suspend fun withSigningAccount() {
        val account = mock(MetaAccount::class.java)
        val prover = mock(StatementStoreMessageProver::class.java)
        whenever(accountRepository.getWalletAccount()).thenReturn(account)
        whenever(proverFactory.createKeyPairProver(account)).thenReturn(prover)
        whenever(prover.generateMessageProof(any())).thenReturn(mock(StatementStoreMessageProof::class.java))
    }

    private fun withStatementsOnTopic(vararg statements: Statement) {
        val page = StatementsPage(statements.toList(), isComplete = true)
        whenever(statementStoreService.subscribeStatements(any())).thenReturn(flowOf(Result.success(page)))
    }

    private suspend fun withStatementSubmissionRecorded() {
        whenever(statementStoreService.submitStatement(any())).thenAnswer { invocation ->
            submittedStatements += invocation.getArgument<Statement>(0)
            Result.success(Unit)
        }
    }

    private fun installation() = ActiveInstallation(
        installationId = ByteArray(32) { 1 }.toDataByteArray(),
        deviceModel = "Pixel 10a",
        operatingSystem = "Android 16",
        activatedAt = Instant.fromEpochMilliseconds(1_700_000_000_000),
    )
}
