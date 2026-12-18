package io.paritytech.polkadotapp.feature_splash_impl.presentation

/** What the splash screen shows while the app decides where it starts. */
sealed interface SplashState {
    data object Starting : SplashState

    data object WaitingForNetwork : SplashState

    /** The app could not read the services and contracts of its Trinity stack, which its features run on. */
    data object ServicesUnavailable : SplashState
}
