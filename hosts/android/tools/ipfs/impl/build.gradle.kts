plugins {
    id("polkadotapp.android.library")
    id("polkadotapp.android.hilt")
}

android {
    namespace = "io.paritytech.polkadotapp.tools_ipfs_impl"
}

dependencies {
    api(project(":tools:ipfs:api"))

    implementation(project(":common"))
    implementation(project(":bindings:truapi-host"))

    implementation(libs.bundles.squareup.okhttp3)

    testImplementation(project(":test-shared"))
    testImplementation(libs.mockk)
}
