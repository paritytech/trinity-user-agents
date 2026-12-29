package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.paritytech.polkadotapp.chains.network.binding.intoBalance
import io.paritytech.polkadotapp.common.data.storage.preferences.Preferences
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_account_api.data.repository.awaitAccountsInitialized
import io.paritytech.polkadotapp.feature_coinage_api.domain.externalPayment.ExternalPaymentService
import io.paritytech.polkadotapp.feature_coinage_api.domain.externalPayment.SettledPayment
import io.paritytech.polkadotapp.feature_products_impl.data.repository.TopUpRepository
import io.paritytech.polkadotapp.feature_products_impl.domain.topUpRequest.TopUpOperation
import io.paritytech.polkadotapp.feature_products_impl.domain.topUpRequest.TopUpStatus
import timber.log.Timber
import uniffi.truapi.ProductId
import uniffi.truapi.ProductValue
import uniffi.truapi.SettledTopUp
import java.math.BigInteger
import javax.inject.Inject
import kotlin.time.ExperimentalTime
import uniffi.truapi.SettledPayment as SettledCorePayment

/**
 * Hands the core what getcash kept in the app's own preferences, where product storage lived before the core held it:
 * the core stores the values as getcash's and takes over the funding its jobs still owe. The top-ups and payments
 * the app settled for getcash go with them, as its funding history.
 *
 * The values are removed only once the core took both, so a launch that fails leaves them for the next one.
 */
@OptIn(ExperimentalTime::class)
class GetcashFundingAdoption @Inject constructor(
    private val preferences: Preferences,
    private val accountRepository: AccountRepository,
    private val runtimeProvider: TrUAPIHostRuntimeProvider,
    private val topUps: TopUpRepository,
    private val payments: ExternalPaymentService,
) {
    suspend fun adoptStored() {
        val stored = storedByProduct()
        if (stored.isEmpty()) return

        // The core stores the values for the wallet signed in.
        accountRepository.awaitAccountsInitialized()
        stored.forEach { (product, values) -> adopt(product, values) }
    }

    private suspend fun adopt(product: String, stored: List<StoredValue>) {
        ProductId.parse(product)
            .flatMap { providerId ->
                runtimeProvider.runtime().flatMap { runtime ->
                    payments.settledPayments(providerId.value).flatMap { settledPayments ->
                        runCancellableCatching {
                            // The history leaves out what belongs to a session, so the sessions come first.
                            val adopted = runtime.adoptGetcashFunding(providerId, stored.map(StoredValue::value))
                            runtime.adoptGetcashHistory(
                                providerId,
                                topUps.settled(providerId).map { it.toSettled() },
                                settledPayments.map { it.toSettled() },
                            )
                            adopted
                        }
                    }
                }
            }
            .onSuccess { adopted ->
                Timber.i("The core took over %d getcash funding sessions", adopted.size)
                stored.forEach { preferences.removeField(it.field) }
            }
            .logFailure("The core did not take over what getcash stored")
    }

    private fun TopUpOperation.toSettled() = SettledTopUp(
        id = id.asHex(),
        amount = amount.toU128(),
        startedAtMs = startedAt.toEpochMilliseconds().toULong(),
        credited = when (val verdict = outcome) {
            is TopUpStatus.Claimed -> amount
            is TopUpStatus.ClaimedPartially -> verdict.actualClaimed
            else -> BigInteger.ZERO.intoBalance()
        }.toU128(),
    )

    private fun SettledPayment.toSettled() = SettledCorePayment(
        id = context.key.id,
        amount = context.amount.toU128(),
        destination = context.destination.value,
        createdAtMs = createdAtMillis.toULong(),
        settledAtMs = settledAtMillis.toULong(),
        paid = paid.toU128(),
    )

    private fun storedByProduct(): Map<String, List<StoredValue>> =
        preferences.fieldsStartingWith(FIELD_PREFIX)
            .mapNotNull(::storedValue)
            .groupBy(StoredValue::product)

    // A field is `ProductStorage.<productId>.<key>`, and the id has dots of its own: getcash's keys all start alike.
    private fun storedValue(field: String): StoredValue? {
        val owned = field.removePrefix(FIELD_PREFIX)
        val keyAt = owned.indexOf(KEY_MARKER)
        if (keyAt <= 0) return null

        val bytes = preferences.getString(field)?.let(::decodeHex)
        if (bytes == null) {
            Timber.w("A value getcash stored does not read as hex and stays where it is")
            return null
        }
        return StoredValue(field, owned.substring(0, keyAt), ProductValue(owned.substring(keyAt + 1), bytes))
    }

    @OptIn(ExperimentalStdlibApi::class)
    private fun decodeHex(hex: String): ByteArray? = runCatching { hex.removePrefix("0x").hexToByteArray() }.getOrNull()

    private class StoredValue(val field: String, val product: String, val value: ProductValue)

    private companion object {
        const val FIELD_PREFIX = "ProductStorage."
        const val KEY_MARKER = ".getsome"
    }
}
