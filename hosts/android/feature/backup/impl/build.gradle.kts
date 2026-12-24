plugins {
    id("polkadotapp.android.library")
    id("polkadotapp.android.compose")
    id("polkadotapp.android.hilt")
    alias(libs.plugins.kotlin.serialization)
}

android {
    namespace = "io.paritytech.polkadotapp.feature_backup_impl"
}

dependencies {
    api(project(":feature:backup:api"))

    implementation(project(":common"))
    implementation(project(":design"))

    implementation(project(":chains"))
    implementation(project(":feature:account:api"))
    implementation(project(":tools:backup:api"))
    implementation(project(":tools:biometrics:api"))
    implementation(project(":feature:chain-resources:api"))

    implementation(libs.hilt.lifecycle.viewmodel.compose)
    implementation(libs.androidx.fragment.ktx)
    implementation(libs.kotlinx.serialization.json)

    testImplementation(project(":test-shared"))
    testImplementation(libs.mockk)
}
