package io.paritytech.polkadotapp.app.root.presentation.root.compose

import android.icu.text.ListFormatter
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.tooling.preview.Preview
import uniffi.truapi.StackNotice
import java.util.Locale
import io.paritytech.polkadotapp.common.R as RCommon

/** What the app tells the user about the stack the core runs, as the core's tracker decides. */
@Composable
fun StackNoticeBanner(
    notice: StackNotice?,
    onCloseClick: (StackNotice) -> Unit,
) {
    // Animating the notice rather than its visibility keeps the text of a notice that goes until it is off screen.
    AnimatedContent(
        targetState = notice,
        transitionSpec = { TopNoticeEnter togetherWith TopNoticeExit },
        label = "stack notice",
    ) { shown ->
        if (shown != null) {
            TopNotice(message = stackNoticeMessage(shown), onCloseClick = { onCloseClick(shown) })
        } else {
            // The content's size animates between the states, so no notice keeps the full width and only the height
            // changes.
            Spacer(Modifier.fillMaxWidth())
        }
    }
}

@Composable
private fun stackNoticeMessage(notice: StackNotice): String = when (notice) {
    StackNotice.Expired -> stringResource(RCommon.string.stack_notice_expired)
    StackNotice.RestartRequired -> stringResource(RCommon.string.stack_notice_restart_required)
    is StackNotice.ChainsOutOfService -> stringResource(
        RCommon.string.stack_notice_chains_out_of_service,
        // The app's strings are English only, so the list joining the chains is too.
        ListFormatter.getInstance(Locale.ENGLISH).format(notice.chains),
    )
    StackNotice.Misconfigured -> stringResource(RCommon.string.stack_notice_misconfigured)
    StackNotice.Stale -> stringResource(RCommon.string.stack_notice_stale)
}

@Preview
@Composable
private fun StackNoticeBannerPreview() {
    TopNotices(modifier = Modifier.fillMaxSize()) {
        StackNoticeBanner(
            notice = StackNotice.ChainsOutOfService(listOf("Hub Chain", "People Chain")),
            onCloseClick = {},
        )
    }
}
