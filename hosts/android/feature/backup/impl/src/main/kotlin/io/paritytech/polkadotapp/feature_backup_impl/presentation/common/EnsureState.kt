package io.paritytech.polkadotapp.feature_backup_impl.presentation.common

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch

// Switches to [loading] before anything suspends, so a second tap finds the loading state and is dropped
// instead of opening a second system sheet. The action sets the state it ends in.
context(scope: CoroutineScope)
internal inline fun <S : Any, reified T : S> MutableStateFlow<S>.ensureIdleStateOnce(
    loading: S,
    noinline action: suspend (T) -> Unit,
) {
    val current = value as? T ?: return
    if (!compareAndSet(current, loading)) return

    scope.launch { action(current) }
}

internal inline fun <S : Any, reified T : S> MutableStateFlow<S>.ensureState(action: (T) -> Unit) {
    val current = value as? T ?: return

    action(current)
}
