package io.paritytech.polkadotapp.feature_backup_impl.domain

object ScreenLockNotSetError : Exception("A passkey needs a screen lock, but none is set")
