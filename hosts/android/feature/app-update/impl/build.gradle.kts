plugins {
    id("polkadotapp.android.library")
    id("polkadotapp.android.compose")
    id("polkadotapp.android.hilt")
}

android {
    namespace = "io.paritytech.polkadotapp.feature_app_update_impl"
}

dependencies {
    api(project(":feature:app-update:api"))

    implementation(project(":design"))
    implementation(project(":tools:remoteconfig:api"))

    testImplementation(project(":test-shared"))
    testImplementation(libs.mockk)
}
