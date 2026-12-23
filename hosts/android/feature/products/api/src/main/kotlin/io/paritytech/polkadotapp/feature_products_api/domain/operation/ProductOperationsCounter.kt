package io.paritytech.polkadotapp.feature_products_api.domain.operation

interface ProductOperationsCounter {
    /** Counts the NFT moves that are not final. The core does not count the other product operations it runs. */
    suspend fun countOpenOperations(): Result<Int>
}
