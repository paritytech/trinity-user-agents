package io.paritytech.polkadotapp.e2e_hooks

import android.app.Activity
import android.app.Application
import android.content.Context
import android.os.Bundle
import android.util.Log
import androidx.fragment.app.Fragment
import androidx.fragment.app.FragmentActivity
import androidx.fragment.app.FragmentManager
import dagger.hilt.android.qualifiers.ApplicationContext
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.presentation.AppInitializer
import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferReceiverCoordinator
import io.paritytech.polkadotapp.feature_device_sync_api.presentation.DeviceTransferRouter
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.DeviceTransferReceiverFragment
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import javax.inject.Inject
import kotlin.time.Duration.Companion.seconds

private const val TAG = "HostPlaygroundE2E"
private val RETRY_DELAY = 20.seconds

/**
 * Activates this install whenever the app stops on the Device Transfer screen.
 *
 * Every run restores the same test account on a fresh install, so an earlier run's active installation record
 * names another installation and the installation check routes here. While the screen is resumed this takes the
 * coordinator's activate-without-transfer path, which publishes this installation's record, and then opens the main
 * screen, just as a person who gave up on the old phone would. Failed attempts are tried again while the screen stays.
 */
class HostPlaygroundE2EInstallationActivator @Inject constructor(
    @param:ApplicationContext private val context: Context,
    private val receiverCoordinator: DeviceTransferReceiverCoordinator,
    private val router: DeviceTransferRouter,
) : AppInitializer {
    private var activation: Job? = null

    context(scope: ComputationalScope)
    override fun initialize(): Result<Unit> = runCatching {
        val fragmentCallbacks = object : FragmentManager.FragmentLifecycleCallbacks() {
            override fun onFragmentResumed(fm: FragmentManager, f: Fragment) {
                if (f is DeviceTransferReceiverFragment) startActivating(scope)
            }

            override fun onFragmentPaused(fm: FragmentManager, f: Fragment) {
                if (f is DeviceTransferReceiverFragment) stopActivating()
            }
        }

        (context as Application).registerActivityLifecycleCallbacks(
            object : Application.ActivityLifecycleCallbacks {
                override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) {
                    (activity as? FragmentActivity)?.supportFragmentManager
                        ?.registerFragmentLifecycleCallbacks(fragmentCallbacks, true)
                }

                override fun onActivityStarted(activity: Activity) = Unit
                override fun onActivityResumed(activity: Activity) = Unit
                override fun onActivityPaused(activity: Activity) = Unit
                override fun onActivityStopped(activity: Activity) = Unit
                override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) = Unit
                override fun onActivityDestroyed(activity: Activity) = Unit
            },
        )
    }

    private fun startActivating(scope: ComputationalScope) {
        if (activation?.isActive == true) return

        activation = scope.launch {
            while (isActive) {
                Log.i(TAG, "device transfer screen shown, activating this installation")
                val result = with(StalenessReportCollector.NoOp) { receiverCoordinator.activateWithoutTransfer() }
                if (result.isSuccess) {
                    Log.i(TAG, "installation activated, opening main")
                    withContext(Dispatchers.Main) { router.openMain() }
                    return@launch
                }
                // By type only, like the seed step.
                Log.e(TAG, "installation activation failed: ${result.exceptionOrNull()?.let { it::class.simpleName }}")
                delay(RETRY_DELAY)
            }
        }
    }

    private fun stopActivating() {
        activation?.cancel()
        activation = null
    }
}
