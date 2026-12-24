import com.android.build.gradle.internal.cxx.configure.gradleLocalProperties

plugins {
    id("polkadotapp.android.library")
    id("polkadotapp.android.hilt")
    alias(libs.plugins.kotlin.serialization)
}

android {
    namespace = "io.paritytech.polkadotapp.tools_passkeys_impl"
    val localProperties = gradleLocalProperties(rootDir, providers)

    flavorDimensions += "distribution"

    productFlavors {
        create("gp") {
            dimension = "distribution"
            buildConfigString("PASSKEY_RP_ID", localProperties.readSecretOrThrow("PASSKEY_RP_ID"))
        }
        create("vanilla") {
            dimension = "distribution"
            buildConfigField("String", "PASSKEY_RP_ID", "null")
        }
    }

    // Credential Manager options build Android Bundles; JVM tests only need them to not throw.
    testOptions.unitTests.isReturnDefaultValues = true
}

dependencies {
    api(project(":tools:passkeys:api"))

    implementation(project(":tools:common"))

    implementation(libs.androidx.credentials.core)
    implementation(libs.androidx.credentials.play)
    implementation(libs.google.play.services.fido)
    implementation(libs.kotlinx.serialization.json)
    implementation(libs.kotlinx.serialization.cbor)

    testImplementation(libs.junit)
    testImplementation(libs.kotlinx.coroutines.test)
    testImplementation(libs.mockk)
}
