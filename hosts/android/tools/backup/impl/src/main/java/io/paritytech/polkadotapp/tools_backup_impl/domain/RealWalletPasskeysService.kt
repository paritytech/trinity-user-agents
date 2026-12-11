package io.paritytech.polkadotapp.tools_backup_impl.domain

import io.paritytech.polkadotapp.common.data.time.TimeProvider
import io.paritytech.polkadotapp.common.utils.blake2b256
import io.paritytech.polkadotapp.tools_backup_api.domain.PasskeyWallet
import io.paritytech.polkadotapp.tools_backup_api.domain.WalletPasskeysService
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeyExistenceCheck
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeyId
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeysService
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PrfPasskey
import javax.inject.Inject
import kotlin.time.ExperimentalTime

private const val WALLET_ENTROPY_SIZE = 16
private const val WALLET_PRF_SALT_LABEL = "polkadot-app/wallet-entropy/v1"
private const val WALLET_PASSKEY_USER_NAME = "Polkadot App"

internal class RealWalletPasskeysService @Inject constructor(
    private val passkeysService: PasskeysService,
    private val timeProvider: TimeProvider,
) : WalletPasskeysService {
    private val walletPrfSalt = WALLET_PRF_SALT_LABEL.encodeToByteArray().blake2b256()

    override fun isAvailable(): Boolean = passkeysService.isAvailable()

    @OptIn(ExperimentalTime::class)
    override suspend fun createWalletPasskey(): Result<PasskeyWallet> {
        val displayName = formatPasskeyDate(timeProvider.now())

        return passkeysService.registerPrfPasskey(WALLET_PASSKEY_USER_NAME, displayName, walletPrfSalt)
            .map(::toPasskeyWallet)
    }

    override suspend fun recoverWalletFromPasskey(): Result<PasskeyWallet> {
        return passkeysService.getPrfPasskey(walletPrfSalt).map(::toPasskeyWallet)
    }

    override suspend fun checkPasskeyExists(id: PasskeyId): Result<Boolean> = passkeysService.checkPrfPasskeyExists(id)

    override fun passkeyExistenceCheck(): PasskeyExistenceCheck = passkeysService.prfPasskeyExistenceCheck()
}

private fun toPasskeyWallet(passkey: PrfPasskey): PasskeyWallet {
    return PasskeyWallet(passkey.id, passkey.prfOutput.copyOf(WALLET_ENTROPY_SIZE))
}
