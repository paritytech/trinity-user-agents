package io.paritytech.polkadotapp.app.root.navigation.remoteconfig

import io.paritytech.polkadotapp.app.root.navigation.BaseNavigator
import io.paritytech.polkadotapp.app.root.navigation.NavigationHolder
import io.paritytech.polkadotapp.tools_remoteconfig_impl.RemoteConfigRouter
import javax.inject.Inject

class RemoteConfigNavigator @Inject constructor(
    navigationHolder: NavigationHolder,
) : BaseNavigator(navigationHolder), RemoteConfigRouter
