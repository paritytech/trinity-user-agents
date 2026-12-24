plugins {
    id("polkadotapp.android.library")
    id("polkadotapp.android.compose")
    id("polkadotapp.android.hilt")
    alias(libs.plugins.kotlin.serialization)
    alias(libs.plugins.kotlin.parcelize)
}

android {
    namespace = "io.paritytech.polkadotapp.feature_device_sync_impl"
}

dependencies {

    implementation(libs.nova.substrate.serialization)

    api(project(":feature:device-sync:api"))
    implementation(project(":feature:sso:api"))
    implementation(project(":feature:chats:api"))
    implementation(project(":feature:chats:transport-protocol"))
    implementation(project(":feature:statement-store:api"))
    implementation(project(":feature:account:api"))
    implementation(project(":feature:coinage:api"))
    implementation(project(":feature:products:api"))
    implementation(project(":tools:media-connection:api"))
    implementation(project(":chains"))

    implementation(project(":common"))
    implementation(project(":design"))

    implementation(libs.androidx.fragment.ktx)

    testImplementation(project(":test-shared"))
    testImplementation(libs.mockk)
}

apply(from = rootProject.file("gradle/truapi-unit-tests.gradle.kts"))
