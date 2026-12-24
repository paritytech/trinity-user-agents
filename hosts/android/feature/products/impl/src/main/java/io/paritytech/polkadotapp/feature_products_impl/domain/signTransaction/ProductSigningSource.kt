package io.paritytech.polkadotapp.feature_products_impl.domain.signTransaction

import dagger.assisted.Assisted
import dagger.assisted.AssistedFactory
import dagger.assisted.AssistedInject
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_products_api.model.ProductAccountId
import io.paritytech.polkadotapp.feature_products_impl.domain.origin.ProductAccountOrigins
import io.paritytech.polkadotapp.feature_products_impl.model.signing.SigningAccount
import io.paritytech.polkadotapp.feature_transactions.api.domain.model.TransactionOrigin
import io.paritytech.polkadotapp.feature_transactions.api.domain.model.asSignedOrigin
import javax.inject.Inject

/**
 * Resolves the signer for a single signing request. Abstracts over whether the request signs with a
 * product account or with the user's identity (wallet) account, so the signing interactors don't
 * need to know which one they're dealing with.
 */
interface ProductSigningSource {
    fun resolveAccount(): SigningAccount

    suspend fun createTransactionOrigin(): Result<TransactionOrigin>
}

class ProductAccountSigningSource @AssistedInject constructor(
    @Assisted private val accountId: ProductAccountId,
    private val productAccountOrigins: ProductAccountOrigins,
) : ProductSigningSource {
    @AssistedFactory
    interface Factory {
        fun create(accountId: ProductAccountId): ProductAccountSigningSource
    }

    override fun resolveAccount(): SigningAccount = SigningAccount.Product(accountId)

    override suspend fun createTransactionOrigin(): Result<TransactionOrigin> {
        return productAccountOrigins.productAccountOrigin(accountId)
    }
}

class IdentityAccountSigningSource @Inject constructor(
    private val accountRepository: AccountRepository,
) : ProductSigningSource {
    override fun resolveAccount(): SigningAccount = SigningAccount.IdentityAccount

    override suspend fun createTransactionOrigin(): Result<TransactionOrigin> {
        return runCatching { accountRepository.getWalletAccount().asSignedOrigin() }
    }
}
