package io.paritytech.polkadotapp.feature_products_api.domain.operation

interface ProductOperationsCounter {
    suspend fun countOpenOperations(): Result<Int>
}
