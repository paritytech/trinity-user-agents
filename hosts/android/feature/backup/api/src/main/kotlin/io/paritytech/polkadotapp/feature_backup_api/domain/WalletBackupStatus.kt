package io.paritytech.polkadotapp.feature_backup_api.domain

import kotlin.time.Instant

/** How the wallet is backed up, derived from what the app recorded when the wallet was made. */
sealed interface WalletBackupStatus {
    /** The wallet's passkey was found at [lastFoundAt]. */
    data class BackedUpWithPasskey(val lastFoundAt: Instant) : WalletBackupStatus

    /** A phrase the app made, or a passkey wallet whose phrase the user confirmed writing down. */
    data object BackedUpWithPhrase : WalletBackupStatus

    /** The passkey wasn't found and the phrase isn't confirmed; the only status that warns. */
    data object PasskeyMissing : WalletBackupStatus

    /** A phrase the user brought, including every wallet made before backups were recorded. */
    data object ImportedPhrase : WalletBackupStatus
}
