package io.paritytech.polkadotapp.feature_sso_impl.domain.signTransaction

import io.paritytech.polkadotapp.common.domain.prompt.HostPrompt
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.feature_products_api.model.signing.SignedTransaction
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningAccount
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningContext
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningRequestBody
import io.paritytech.polkadotapp.feature_sso_impl.domain.model.SsoSessionData
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.model.SsoSessionResponse

/**
 * Answers with the response the SSO peer still needs: none once an approval went out, which the sheet sends
 * itself so a failed send is shown there and can be retried.
 */
class SsoSigningContext(
    sessionData: SsoSessionData,
    override val signingRequestBody: SigningRequestBody,
    override val signingAccount: SigningAccount,
    private val respond: suspend (SsoSessionResponse.Content) -> Result<Unit>,
) : HostPrompt<SsoSessionResponse.Content?>(dismissed = signingRequestBody.rejection()), SigningContext {
    override val requesterName: String = sessionData.name
    override val requesterIconUrl: String = sessionData.icon

    override suspend fun approve(sign: suspend () -> Result<SignedTransaction>): Result<Unit> =
        sign().flatMap(::signedResponse).flatMap { respond(it) }.map { answer(null) }

    private fun signedResponse(signedTransaction: SignedTransaction): Result<SsoSessionResponse.Content> =
        when (signedTransaction) {
            is SignedTransaction.GeneralTransaction ->
                Result.success(SsoSessionResponse.Content.SignedGeneralTransaction(signedTransaction.signedTx))
            is SignedTransaction.Raw -> if (signingRequestBody is SigningRequestBody.RawLegacy) {
                Result.success(SsoSessionResponse.Content.SignedRawLegacy(signedTransaction.signature))
            } else {
                Result.success(SsoSessionResponse.Content.SignedPayload(signedTransaction))
            }
            is SignedTransaction.PayloadJson -> Result.success(SsoSessionResponse.Content.SignedPayload(signedTransaction))
            // Unreachable: SignVrfRequest is served by AccountsProtocol, which owns its own context.
            is SignedTransaction.Vrf -> Result.failure(
                IllegalStateException("VRF results are delivered via AccountsProtocol, not SsoSigningContext")
            )
        }
}

private fun SigningRequestBody.rejection(): SsoSessionResponse.Content = when (this) {
    // SignVrf is unreachable here, see SsoSigningContext.signedResponse.
    is SigningRequestBody.Transaction, is SigningRequestBody.Raw, is SigningRequestBody.SignVrf ->
        SsoSessionResponse.Content.FailedToSignTransaction("Rejected")
    is SigningRequestBody.CreateTransaction -> SsoSessionResponse.Content.FailedToCreateTransaction("Rejected")
    is SigningRequestBody.RawLegacy -> SsoSessionResponse.Content.FailedToSignRawLegacy("Rejected")
    is SigningRequestBody.TransactionLegacy -> SsoSessionResponse.Content.FailedToSignTransaction("Rejected")
    is SigningRequestBody.CreateTransactionLegacy -> SsoSessionResponse.Content.FailedToCreateTransaction("Rejected")
}
