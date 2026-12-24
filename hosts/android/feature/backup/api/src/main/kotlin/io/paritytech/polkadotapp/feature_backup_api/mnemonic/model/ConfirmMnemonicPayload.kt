package io.paritytech.polkadotapp.feature_backup_api.mnemonic.model

import android.os.Parcelable
import io.paritytech.polkadotapp.feature_backup_api.mnemonic.model.parcel.MnemonicParcelable
import kotlinx.parcelize.Parcelize

@Parcelize
class ConfirmMnemonicPayload(
    val mnemonic: MnemonicParcelable,
    val purpose: Purpose,
) : Parcelable {
    enum class Purpose {
        /** Onboarding: the confirmed phrase becomes the wallet, and Claim username gets the CREATED result. */
        CREATE_WALLET,

        /** Settings: the passkey wallet's phrase is marked as written down, then Backup status shows again. */
        CONFIRM_BACKUP,
    }
}
