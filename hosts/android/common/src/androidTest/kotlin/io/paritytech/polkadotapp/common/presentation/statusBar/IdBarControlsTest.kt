package io.paritytech.polkadotapp.common.presentation.statusBar

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalInspectionMode
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertHeightIsEqualTo
import androidx.compose.ui.test.assertWidthIsEqualTo
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.test.ext.junit.runners.AndroidJUnit4
import io.paritytech.polkadotapp.design.components.docklet.DockletGlassTheme
import io.paritytech.polkadotapp.design.components.idBar.IdBarCircleButton
import io.paritytech.polkadotapp.design.components.idBar.IdBarMetrics
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class IdBarControlsTest {
    @get:Rule
    val compose = createComposeRule()

    @Test
    fun circleButtonKeepsItsIconAtGlyphSize() {
        setBar {
            IdBarCircleButton(contentDescription = BUTTON, onClick = {}) {
                Box(Modifier.testTag(ICON_TAG).size(IdBarMetrics.GlyphSize))
            }
        }

        compose.onNodeWithTag(ICON_TAG, useUnmergedTree = true)
            .assertWidthIsEqualTo(IdBarMetrics.GlyphSize)
            .assertHeightIsEqualTo(IdBarMetrics.GlyphSize)
    }

    @Test
    fun aClickablePillIsAnnouncedAsAButton() {
        setBar { IdBarPill(title = TITLE, contentDescription = PILL, onClick = {}) }

        compose.onNodeWithContentDescription(PILL).assert(isButton)
    }

    @Test
    fun aPillWithoutAnActionIsNotAnnouncedAsAButton() {
        setBar { IdBarPill(title = TITLE, contentDescription = PILL, onClick = null) }

        compose.onNodeWithContentDescription(PILL).assert(!isButton)
    }

    private fun setBar(content: @Composable () -> Unit) {
        compose.setContent {
            CompositionLocalProvider(LocalInspectionMode provides true) {
                PolkadotTheme {
                    DockletGlassTheme(content = content)
                }
            }
        }
    }

    private companion object {
        const val BUTTON = "button"
        const val PILL = "pill"
        const val TITLE = "Title"
        const val ICON_TAG = "icon"
        val isButton = SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button)
    }
}
