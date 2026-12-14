package io.paritytech.polkadotapp.tools_integrity_impl.data.interceptors

import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.mapError
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.tools_integrity_api.domain.error.IntegrityError
import io.paritytech.polkadotapp.tools_integrity_api.interceptors.BackendIntegrityInterceptor
import io.paritytech.polkadotapp.tools_integrity_api.network.BackendErrorCodes
import io.paritytech.polkadotapp.tools_integrity_api.network.hasBackendError
import io.paritytech.polkadotapp.tools_integrity_impl.data.api.IntegrityApi
import io.paritytech.polkadotapp.tools_integrity_impl.data.integrity.IntegrityParamsInjector
import kotlinx.coroutines.runBlocking
import okhttp3.Interceptor
import okhttp3.Request
import okhttp3.Response
import retrofit2.Retrofit
import java.net.HttpURLConnection
import javax.inject.Inject

class RealBackendIntegrityInterceptor @Inject constructor(
    private val integrityParamsInjectors: List<@JvmSuppressWildcards IntegrityParamsInjector>,
) : BackendIntegrityInterceptor() {
    lateinit var integrityApi: IntegrityApi

    override fun initRetrofit(retrofit: Retrofit) {
        this.integrityApi = retrofit.create(IntegrityApi::class.java)
    }

    override fun proceedWithIntegrity(chain: Interceptor.Chain): Result<Response> {
        val firstResult = proceedWithInjector(chain, integrityParamsInjectors.first())

        return integrityParamsInjectors.drop(1).fold(firstResult) { result, nextInjector ->
            if (!result.shouldTryNextInjector()) return@fold result

            result.onSuccess(Response::close)
            proceedWithInjector(chain, nextInjector)
        }
    }

    private fun proceedWithInjector(chain: Interceptor.Chain, injector: IntegrityParamsInjector): Result<Response> {
        return buildInterceptedRequest(chain.request(), injector).map(chain::proceed)
    }

    private fun buildInterceptedRequest(request: Request, injector: IntegrityParamsInjector): Result<Request> {
        return runBlocking {
            val requestBuilder = request.newBuilder()

            runCancellableCatching { integrityApi.fetchChallenge().challenge }
                // The challenge round trip is plain networking, so a failure here is retryable.
                .mapError { IntegrityError.AttestationTransient }
                .flatMap { challenge ->
                    injector(requestBuilder, integrityApi, challenge)
                }
                .map { requestBuilder.build() }
                .logFailure("Failed to add integrity headers")
        }
    }

    private fun Result<Response>.shouldTryNextInjector(): Boolean = fold(
        onSuccess = { response -> response.isAttestationRejected() },
        onFailure = { error -> error == IntegrityError.AttestationUnavailable },
    )

    private fun Response.isAttestationRejected(): Boolean {
        return hasBackendError(HttpURLConnection.HTTP_FORBIDDEN, BackendErrorCodes.INTEGRITY_FAILED)
    }
}
