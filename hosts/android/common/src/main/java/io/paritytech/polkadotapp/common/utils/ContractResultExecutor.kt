package io.paritytech.polkadotapp.common.utils

import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContract
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.LifecycleOwner
import io.paritytech.polkadotapp.common.domain.errors.UserCancellation
import io.paritytech.polkadotapp.common.presentation.resources.ContextManager
import kotlinx.coroutines.CancellableContinuation
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import java.util.UUID
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.coroutines.resume

// The user left the screen that waited for the result, so callers ignore it like a cancellation.
class ActivityResultLostException(message: String) : IllegalStateException(message), UserCancellation

class NoAttachedActivityException(message: String) : IllegalStateException(message)

abstract class ContractResultExecutor<I, O, T>(
    private val contextManager: ContextManager,
    private val coroutineDispatchers: CoroutineDispatchers,
    private val contract: ActivityResultContract<I, O>,
) {
    protected abstract fun createInput(): I
    protected abstract fun handleResult(result: O): Result<T>

    // Registering a result launcher and a lifecycle observer is only allowed on the main thread.
    suspend fun execute(): Result<T> = withContext(coroutineDispatchers.main) {
        val activity = contextManager.getActivity() ?: return@withContext Result.failure(noActivityError())

        awaitResult(activity)
    }

    private suspend fun awaitResult(activity: ComponentActivity): Result<T> = suspendCancellableCoroutine { continuation ->
        val pendingResult = PendingContractResult(activity, continuation)

        // Lifecycle observers may only be removed on the main thread; cancellation can come from any.
        continuation.invokeOnCancellation { activity.runOnUiThread(pendingResult::release) }
        pendingResult.launch()
    }

    private fun noActivityError(): NoAttachedActivityException {
        val contractName = contract::class.simpleName

        return NoAttachedActivityException("Expected an attached activity to launch $contractName, but none is attached")
    }

    private inner class PendingContractResult(
        private val activity: ComponentActivity,
        private val continuation: CancellableContinuation<Result<T>>,
    ) : LifecycleEventObserver {
        private val released = AtomicBoolean(false)
        private val registryKey = UUID.randomUUID().toString()
        private val launcher = activity.activityResultRegistry.register(registryKey, contract, ::onOutput)

        fun launch() {
            activity.lifecycle.addObserver(this)
            launcher.launch(createInput())
        }

        fun release() {
            if (!released.compareAndSet(false, true)) return

            launcher.unregister()
            activity.lifecycle.removeObserver(this)
        }

        override fun onStateChanged(source: LifecycleOwner, event: Lifecycle.Event) {
            if (event != Lifecycle.Event.ON_DESTROY) return

            release()
            val error = lostResultError()
            if (continuation.isActive) continuation.resume(Result.failure(error))
        }

        private fun onOutput(output: O) {
            release()
            if (!continuation.isActive) return

            val result = handleResult(output)
            continuation.resume(result)
        }

        private fun lostResultError(): ActivityResultLostException {
            val contractName = contract::class.simpleName
            val activityName = activity::class.simpleName

            return ActivityResultLostException("Expected a $contractName result, but $activityName was destroyed first")
        }
    }
}
