package io.paritytech.polkadotapp.feature_products_impl.presentation.stackNotice

import dagger.Lazy
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import uniffi.truapi.StackNotice
import uniffi.truapi.StackNoticeChange
import uniffi.truapi.StackNoticeTracker
import uniffi.truapi.StackStatus
import javax.inject.Inject
import javax.inject.Singleton

/**
 * What the app's stack banner shows, as [tracker] decides from each status of the stack the core runs. One instance
 * serves the whole process, so a notice the user closed stays closed until the app is started again.
 *
 * The tracker is made with the first status, which the core reports off the main thread: making it loads the core,
 * and the app builds this on the main thread at start.
 */
@Singleton
class StackNotices @Inject constructor(private val tracker: Lazy<StackNoticeTracker>) {
    private val lock = Any()
    private val notice = MutableStateFlow<StackNotice?>(null)

    /** The notice the banner shows, or none. */
    val shown: StateFlow<StackNotice?> = notice.asStateFlow()

    /** Takes [status], the latest the core reported. */
    fun update(status: StackStatus) = synchronized(lock) { apply(tracker.get().update(status)) }

    /** Takes the user closing the banner while it showed [closed]. */
    fun close(closed: StackNotice) = synchronized(lock) { apply(tracker.get().close(closed)) }

    // Called under the lock, so an answer is on screen before the tracker gives the next one: a closed notice cannot
    // come back from an answer given before the user closed it.
    private fun apply(change: StackNoticeChange) {
        when (change) {
            is StackNoticeChange.Show -> notice.value = change.notice
            StackNoticeChange.Hide -> notice.value = null
            StackNoticeChange.Keep -> Unit
        }
    }
}
