package io.paritytech.polkadotapp.feature_sso_impl.presentation.pairRequest

import android.os.Parcelable
import kotlinx.parcelize.Parcelize

@Parcelize
class PairRequestPayload(val deeplink: String) : Parcelable
