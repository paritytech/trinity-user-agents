package io.paritytech.polkadotapp.feature_products_impl.presentation.initialization

import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.presentation.AppInitializer
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.GetcashFundingAdoption
import kotlinx.coroutines.launch
import javax.inject.Inject

class GetcashFundingAdoptionInitializer @Inject constructor(
    private val adoption: GetcashFundingAdoption,
) : AppInitializer {
    context(scope: ComputationalScope)
    override fun initialize(): Result<Unit> {
        scope.launch { adoption.adoptStored() }
        return Result.success(Unit)
    }
}
