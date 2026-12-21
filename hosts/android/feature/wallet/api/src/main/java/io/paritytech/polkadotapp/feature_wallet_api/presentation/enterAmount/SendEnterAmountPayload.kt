package io.paritytech.polkadotapp.feature_wallet_api.presentation.enterAmount

import android.os.Parcelable
import io.paritytech.polkadotapp.feature_account_api.presentation.address.model.ExtractedAddressParcel
import kotlinx.parcelize.Parcelize
import java.math.BigInteger

@Parcelize
data class SendEnterAmountPayload(
    val showTransactionResult: Boolean,
    val transferMethod: TransferMethodPayload,
    val amountPreset: AmountPreset?
) : Parcelable

@Parcelize
class AmountPreset(
    val amount: BigInteger,
    val lockAmount: Boolean
) : Parcelable

sealed interface TransferMethodPayload : Parcelable {
    /**
     * Recipient receives coins via an in-chat memo transfer. User must have an established chat with recipient.
     */
    @Parcelize
    data class CoinsViaChat(val recipient: ExtractedAddressParcel) : TransferMethodPayload

    /**
     * Recipient receives unshielded pusd. Recipient can be any account.
     */
    @Parcelize
    data class UnloadIntoExternal(val recipient: ExtractedAddressParcel) : TransferMethodPayload
}
