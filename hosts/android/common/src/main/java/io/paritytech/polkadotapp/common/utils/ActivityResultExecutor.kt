package io.paritytech.polkadotapp.common.utils

import android.content.Intent
import androidx.activity.result.ActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import io.paritytech.polkadotapp.common.presentation.resources.ContextManager

abstract class ActivityResultExecutor<T>(
    contextManager: ContextManager,
    coroutineDispatchers: CoroutineDispatchers,
) : ContractResultExecutor<Intent, ActivityResult, T>(
    contextManager,
    coroutineDispatchers,
    ActivityResultContracts.StartActivityForResult(),
) {
    protected abstract fun createIntent(): Intent

    final override fun createInput(): Intent = createIntent()
}
