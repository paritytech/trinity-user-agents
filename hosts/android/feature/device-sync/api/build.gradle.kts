plugins {
    id("polkadotapp.android.library")
    alias(libs.plugins.kotlin.parcelize)
}

android {
    namespace = "io.paritytech.polkadotapp.feature_device_sync_api"
}

dependencies {
    implementation(project(":common"))
    implementation(project(":feature:sso:api"))

    implementation(libs.androidx.work.runtime)
    implementation(libs.hilt.android)
}
