package io.paritytech.polkadotapp.common.presentation.theme

import io.paritytech.polkadotapp.common.data.storage.preferences.Editor
import io.paritytech.polkadotapp.common.data.storage.preferences.Preferences
import io.paritytech.polkadotapp.design.theme.AppTheme
import io.paritytech.polkadotapp.test_shared.whenever
import org.junit.Assert.assertEquals
import org.junit.Test
import org.mockito.Mockito.mock
import org.mockito.Mockito.verify

private const val THEME_KEY = "selected_app_theme_id"

class RealAppThemeSelectorTest {
    private val preferences: Preferences = mock(Preferences::class.java)
    private val editor: Editor = mock(Editor::class.java)

    @Test
    fun `selected theme starts as the stored theme when a theme id is stored`() {
        withStoredThemeId(AppTheme.Designed.Tokyo.id)

        assertEquals(AppTheme.Designed.Tokyo, RealAppThemeSelector(preferences).selectedTheme.value)
    }

    @Test
    fun `selected theme starts as the stored hue when a hue key is stored`() {
        withStoredThemeId("d200")

        assertEquals(AppTheme.Hue(200, night = true), RealAppThemeSelector(preferences).selectedTheme.value)
    }

    @Test
    fun `selected theme starts as the default when the stored hue is out of range`() {
        withStoredThemeId("h360")

        assertEquals(AppTheme.DEFAULT, RealAppThemeSelector(preferences).selectedTheme.value)
    }

    @Test
    fun `selected theme starts as the default when no theme id is stored`() {
        withStoredThemeId(null)

        assertEquals(AppTheme.DEFAULT, RealAppThemeSelector(preferences).selectedTheme.value)
    }

    @Test
    fun `selected theme starts as the default when the stored id is unknown`() {
        withStoredThemeId("removed-theme")

        assertEquals(AppTheme.DEFAULT, RealAppThemeSelector(preferences).selectedTheme.value)
    }

    @Test
    fun `selected theme and stored id change when a theme is selected`() {
        withStoredThemeId(null)
        withPreferencesEditor()
        val selector = RealAppThemeSelector(preferences)

        selector.select(AppTheme.Berlin(night = false))

        verifyThemeIdStored(AppTheme.Berlin(night = false))
        assertEquals(AppTheme.Berlin(night = false), selector.selectedTheme.value)
    }

    @Test
    fun `a selected hue is stored under its key`() {
        withStoredThemeId(null)
        withPreferencesEditor()
        val selector = RealAppThemeSelector(preferences)

        selector.select(AppTheme.Hue(13, night = false))

        verifyThemeIdStored(AppTheme.Hue(13, night = false))
        assertEquals("h13", selector.selectedTheme.value.id)
    }

    private fun withStoredThemeId(id: String?) {
        whenever(preferences.getString(THEME_KEY)).thenReturn(id)
    }

    private fun withPreferencesEditor() {
        whenever(preferences.edit()).thenReturn(editor)
    }

    private fun verifyThemeIdStored(theme: AppTheme) {
        verify(editor).putString(THEME_KEY, theme.id)
        verify(editor).apply()
    }
}
