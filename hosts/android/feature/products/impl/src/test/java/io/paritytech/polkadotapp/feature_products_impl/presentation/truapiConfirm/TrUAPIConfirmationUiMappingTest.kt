package io.paritytech.polkadotapp.feature_products_impl.presentation.truapiConfirm

import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIConfirmation
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.toConfirmation
import kotlinx.collections.immutable.persistentListOf
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.HonourAction
import uniffi.truapi.HonourDirection
import uniffi.truapi.HonourNotice
import uniffi.truapi.HonourVoteRemoval
import uniffi.truapi.HonourSheet
import uniffi.truapi.ProductId
import uniffi.truapi.ServicePersonhoodProofReview
import uniffi.truapi.UserConfirmationReview
import kotlin.time.Instant
import io.paritytech.polkadotapp.common.R as RCommon

class TrUAPIConfirmationUiMappingTest {
    private val caller = ProductId.parse("caller.dot").getOrThrow()

    @Test
    fun `personhood review names its requester and offers a one-time choice without technical details`() {
        val review = UserConfirmationReview.ServicePersonhoodProof(ServicePersonhoodProofReview(productId = caller))
        val state = (review.toConfirmation() as TrUAPIConfirmation.Prompt).toUiState()

        assertEquals(
            TrUAPIConfirmationUiState(
                titleRes = RCommon.string.truapi_confirm_title_service_personhood,
                productId = caller,
                details = persistentListOf(),
                closeOnly = false,
                descriptionRes = RCommon.string.truapi_confirm_description_service_personhood,
                approveRes = RCommon.string.truapi_confirm_allow,
                rejectRes = RCommon.string.truapi_confirm_deny,
            ),
            state,
        )
    }

    @Test
    fun `honour vote removing other subject vote`() {
        val prompt = honour(
            action = HonourAction.Vote(HonourDirection.UP),
            sheet = HonourSheet.Confirm(HonourVoteRemoval.OtherSubject(direction = HonourDirection.DOWN, voteTime = 7u)),
        )

        val expected = TrUAPIConfirmationUiState(
            titleRes = RCommon.string.truapi_confirm_title_honour_vote,
            productId = caller,
            details = persistentListOf(
                TrUAPIConfirmationDetail(RCommon.string.truapi_confirm_label_honour_subject, DetailValue.Text("chess.dot")),
                TrUAPIConfirmationDetail(
                    RCommon.string.truapi_confirm_label_honour_direction,
                    DetailValue.Resource(RCommon.string.truapi_confirm_value_honour_up),
                ),
                TrUAPIConfirmationDetail(
                    RCommon.string.truapi_confirm_label_honour_removes_other,
                    DetailValue.Resource(RCommon.string.truapi_confirm_value_honour_down),
                ),
                TrUAPIConfirmationDetail(
                    RCommon.string.truapi_confirm_label_honour_vote_time,
                    DetailValue.DateTime(Instant.fromEpochSeconds(7)),
                ),
            ),
            closeOnly = false,
        )
        assertEquals(expected, prompt.toUiState())
    }

    @Test
    fun `honour clear of subject vote`() {
        val prompt = honour(
            action = HonourAction.Clear,
            sheet = HonourSheet.Confirm(HonourVoteRemoval.SameSubject(direction = HonourDirection.UP, voteTime = 9u)),
        )

        val expected = TrUAPIConfirmationUiState(
            titleRes = RCommon.string.truapi_confirm_title_honour_clear,
            productId = caller,
            details = persistentListOf(
                TrUAPIConfirmationDetail(RCommon.string.truapi_confirm_label_honour_subject, DetailValue.Text("chess.dot")),
                TrUAPIConfirmationDetail(
                    RCommon.string.truapi_confirm_label_honour_clears,
                    DetailValue.Resource(RCommon.string.truapi_confirm_value_honour_up),
                ),
                TrUAPIConfirmationDetail(
                    RCommon.string.truapi_confirm_label_honour_vote_time,
                    DetailValue.DateTime(Instant.fromEpochSeconds(9)),
                ),
            ),
            closeOnly = false,
        )
        assertEquals(expected, prompt.toUiState())
    }

    @Test
    fun `honour notice close button only`() {
        val prompt = honour(
            action = HonourAction.Vote(HonourDirection.DOWN),
            sheet = HonourSheet.Notice(HonourNotice.ChangeTooSoon(availableAt = 5u)),
        )

        val expected = TrUAPIConfirmationUiState(
            titleRes = RCommon.string.truapi_confirm_title_honour_vote,
            productId = caller,
            details = persistentListOf(
                TrUAPIConfirmationDetail(RCommon.string.truapi_confirm_label_honour_subject, DetailValue.Text("chess.dot")),
                TrUAPIConfirmationDetail(
                    RCommon.string.truapi_confirm_label_honour_direction,
                    DetailValue.Resource(RCommon.string.truapi_confirm_value_honour_down),
                ),
                TrUAPIConfirmationDetail(
                    RCommon.string.truapi_confirm_label_honour_change_from,
                    DetailValue.DateTime(Instant.fromEpochSeconds(5)),
                ),
            ),
            closeOnly = true,
        )
        assertEquals(expected, prompt.toUiState())
    }

    private fun honour(action: HonourAction, sheet: HonourSheet) =
        TrUAPIConfirmation.Honour(requesterProductId = caller, subject = "chess.dot", action = action, sheet = sheet)
}
