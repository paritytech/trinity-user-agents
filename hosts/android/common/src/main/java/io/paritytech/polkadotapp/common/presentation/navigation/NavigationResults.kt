package io.paritytech.polkadotapp.common.presentation.navigation

import androidx.lifecycle.LifecycleOwner
import androidx.navigation.NavController

// The entry is captured once: by the time onResult returns, it may have navigated away and
// set a result of its own on the entry that is now current.
internal fun <T : Any> NavController.observeNavigationResult(
    key: String,
    lifecycleOwner: LifecycleOwner,
    onResult: (T) -> Unit,
) {
    val resultHandle = currentBackStackEntry?.savedStateHandle ?: return

    resultHandle.getLiveData<T>(key).observe(lifecycleOwner) { result ->
        resultHandle.remove<T>(key)
        onResult(result)
    }
}
