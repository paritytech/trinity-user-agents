plugins {
    id("polkadotapp.android.library")
}

android {
    namespace = "io.paritytech.polkadotapp.tools_passkeys_api"
}

dependencies {
    api(project(":common"))
}
