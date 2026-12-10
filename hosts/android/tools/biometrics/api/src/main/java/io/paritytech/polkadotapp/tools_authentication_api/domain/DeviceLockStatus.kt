package io.paritytech.polkadotapp.tools_authentication_api.domain

interface DeviceLockStatus {
    /**
     * Returns whether the phone has a screen lock (PIN, pattern, password or biometrics) set.
     */
    fun isDeviceSecure(): Boolean
}
