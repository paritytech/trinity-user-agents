package io.paritytech.polkadotapp.feature_usernames_impl.presentation.claim

import android.os.Parcelable
import kotlinx.parcelize.Parcelize

/** How the claim starts when the Minimal screen hands over to it. */
sealed interface ClaimUsernamePayload : Parcelable {
    @Parcelize
    data object Restored : ClaimUsernamePayload

    companion object {
        val KEY: String = ClaimUsernamePayload::class.java.name
    }
}
