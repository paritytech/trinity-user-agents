package io.paritytech.polkadotapp.feature_backup_impl.domain

import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeyId
import kotlin.time.Instant

sealed interface WalletBackup {
    data class Passkey(
        val id: PasskeyId,
        val lastCheck: PasskeyCheck,
        val isPhraseConfirmed: Boolean,
    ) : WalletBackup

    data object GeneratedPhrase : WalletBackup

    // Also every wallet made before backups were recorded.
    data object ImportedPhrase : WalletBackup
}

data class PasskeyCheck(val exists: Boolean, val checkedAt: Instant)
