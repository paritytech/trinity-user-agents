package io.paritytech.polkadotapp.feature_products_api.model

import uniffi.truapi.WorkerSource

sealed interface ProductExecutable {
    val appVersion: SemVer

    data class App(
        val host: ExecutableHost,
        override val appVersion: SemVer,
    ) : ProductExecutable

    data class Widget(
        val host: ExecutableHost,
        override val appVersion: SemVer,
        val description: String?,
        val heights: List<Int>,
        val width: Int,
    ) : ProductExecutable

    data class Worker(
        val source: WorkerSource,
        override val appVersion: SemVer,
        val includesChat: Boolean,
        val includesPocket: Boolean,
        val pocketCards: List<PocketCardDefinition>,
    ) : ProductExecutable
}
