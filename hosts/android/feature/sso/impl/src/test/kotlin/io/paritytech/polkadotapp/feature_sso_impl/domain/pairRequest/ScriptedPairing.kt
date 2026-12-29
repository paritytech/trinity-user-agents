package io.paritytech.polkadotapp.feature_sso_impl.domain.pairRequest

import io.mockk.mockk
import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import io.paritytech.polkadotapp.feature_sso_api.domain.PairedHosts
import uniffi.truapi.PairHostOutcome
import uniffi.truapi.PairHostReview

/** Paired hosts whose pairing runs [pairing]. mockk cannot stub a function that takes a context parameter. */
internal fun pairedHostsThatPair(
    pairing: suspend (confirm: suspend (PairHostReview) -> Boolean) -> Result<PairHostOutcome>,
): PairedHosts = object : PairedHosts by mockk() {
    context(diagnostics: StalenessReportCollector)
    override suspend fun pair(deeplink: String, confirm: suspend (PairHostReview) -> Boolean) = pairing(confirm)
}
