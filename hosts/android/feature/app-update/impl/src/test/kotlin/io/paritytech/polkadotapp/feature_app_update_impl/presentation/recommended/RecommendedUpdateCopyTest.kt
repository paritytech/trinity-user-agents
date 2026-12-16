package io.paritytech.polkadotapp.feature_app_update_impl.presentation.recommended

import io.paritytech.polkadotapp.feature_app_update_api.domain.model.AppUpdateMethod
import org.junit.Assert.assertEquals
import org.junit.Test

class RecommendedUpdateCopyTest {
    @Test
    fun `Google Play has the update downloaded before the sheet shows, so the sheet offers the relaunch that installs it`() {
        assertEquals(RecommendedUpdateCopy.Downloaded, RecommendedUpdateCopy.of(AppUpdateMethod.GooglePlay))
    }

    @Test
    fun `an install that follows a link still has to fetch the build, so the sheet offers the update`() {
        assertEquals(RecommendedUpdateCopy.Available, RecommendedUpdateCopy.of(AppUpdateMethod.Link("https://example.com")))
    }
}
