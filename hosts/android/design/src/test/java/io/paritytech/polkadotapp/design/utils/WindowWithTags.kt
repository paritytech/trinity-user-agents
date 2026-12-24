package io.paritytech.polkadotapp.design.utils

import android.view.View
import android.view.Window
import io.paritytech.polkadotapp.test_shared.any
import io.paritytech.polkadotapp.test_shared.anyInt
import io.paritytech.polkadotapp.test_shared.whenever
import org.mockito.Mockito.doAnswer
import org.mockito.Mockito.mock

internal class WindowWithTags {
    val window: Window = mock()
    private val tags = mutableMapOf<Int, Any?>()

    init {
        val decorView: View = mock()
        whenever(window.decorView).thenReturn(decorView)
        whenever(decorView.getTag(anyInt())).thenAnswer { invocation -> tags[invocation.getArgument(0)] }
        doAnswer { invocation ->
            tags[invocation.getArgument(0)] = invocation.getArgument(1)
            null
        }.`when`(decorView).setTag(anyInt(), any())
    }
}
