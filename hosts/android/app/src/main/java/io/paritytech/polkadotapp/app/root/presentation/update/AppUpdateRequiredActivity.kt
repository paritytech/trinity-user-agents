package io.paritytech.polkadotapp.app.root.presentation.update

import android.content.Context
import android.content.Intent
import android.graphics.Color
import android.os.Bundle
import androidx.activity.SystemBarStyle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.appcompat.app.AppCompatActivity
import androidx.compose.runtime.getValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dagger.hilt.android.AndroidEntryPoint
import io.paritytech.polkadotapp.app.BuildConfig
import io.paritytech.polkadotapp.app.root.domain.update.AppUpdatePrompt
import io.paritytech.polkadotapp.app.root.domain.update.AppUpdatePromptService
import io.paritytech.polkadotapp.common.utils.browseUrl
import io.paritytech.polkadotapp.common.utils.observe
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import kotlinx.coroutines.flow.MutableStateFlow
import javax.inject.Inject

/**
 * Blocks the app while its build is below the minimum. An activity of its own, so no sheet or dialog the app opens
 * later can cover it.
 */
@AndroidEntryPoint
class AppUpdateRequiredActivity : AppCompatActivity() {
    @Inject
    lateinit var appUpdatePromptService: AppUpdatePromptService

    private val updateUrl = MutableStateFlow<String?>(null)

    companion object {
        fun newIntent(context: Context) = Intent(context, AppUpdateRequiredActivity::class.java)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT)
        )

        super.onCreate(savedInstanceState)

        appUpdatePromptService.observe(installedBuild = BuildConfig.VERSION_CODE.toLong()).observe { prompt ->
            if (prompt is AppUpdatePrompt.Required) {
                updateUrl.value = prompt.updateUrl
            } else {
                finish()
            }
        }

        setContent {
            BackHandler {}

            val url by updateUrl.collectAsStateWithLifecycle()
            PolkadotTheme {
                RequiredUpdateScreen(updateUrl = url, onUpdateClick = { link -> browseUrl(link) })
            }
        }
    }
}
