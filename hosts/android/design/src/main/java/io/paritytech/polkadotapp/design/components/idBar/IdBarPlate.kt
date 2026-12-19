package io.paritytech.polkadotapp.design.components.idBar

import androidx.compose.runtime.Immutable
import androidx.compose.runtime.compositionLocalOf
import io.paritytech.polkadotapp.design.components.docklet.DockletBackdrop

@Immutable
data class IdBarPlateBackground(val backdrop: DockletBackdrop?)

val LocalIdBarPlateBackground = compositionLocalOf { IdBarPlateBackground(backdrop = null) }
