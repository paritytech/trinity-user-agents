plugins {
    id("polkadotapp.android.library")
    id("polkadotapp.android.hilt")
}

android {
    namespace = "io.paritytech.polkadotapp.e2e_hooks"

    flavorDimensions += "distribution"

    productFlavors {
        create("gp") { dimension = "distribution" }
        create("vanilla") { dimension = "distribution" }
    }
}

dependencies {
    implementation(project(":common"))
    implementation(project(":feature:app-update:api"))
    implementation(project(":feature:backup:impl"))
    implementation(project(":feature:device-sync:api"))
    implementation(project(":feature:device-sync:impl"))
    implementation(project(":feature:settings:api"))
    implementation(project(":feature:usernames:api"))
}
