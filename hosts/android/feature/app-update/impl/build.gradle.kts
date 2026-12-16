plugins {
    id("polkadotapp.android.library")
    id("polkadotapp.android.compose")
    id("polkadotapp.android.hilt")
}

android {
    namespace = "io.paritytech.polkadotapp.feature_app_update_impl"

    flavorDimensions += "distribution"

    productFlavors {
        create("gp") { dimension = "distribution" }
        create("vanilla") { dimension = "distribution" }
    }
}

dependencies {
    api(project(":feature:app-update:api"))

    implementation(project(":design"))
    implementation(project(":tools:remoteconfig:api"))

    "gpImplementation"(libs.google.app.update)
    "gpImplementation"(project(":tools:common"))

    testImplementation(project(":test-shared"))
    testImplementation(libs.mockk)
}
