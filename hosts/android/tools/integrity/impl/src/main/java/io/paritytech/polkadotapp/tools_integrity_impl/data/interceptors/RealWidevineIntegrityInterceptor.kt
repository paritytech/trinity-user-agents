package io.paritytech.polkadotapp.tools_integrity_impl.data.interceptors

import io.paritytech.polkadotapp.tools_integrity_api.interceptors.CallWithWidevineIntegrity
import io.paritytech.polkadotapp.tools_integrity_api.interceptors.WidevineIntegrityInterceptor
import io.paritytech.polkadotapp.tools_integrity_api.network.BackendErrorCodes
import io.paritytech.polkadotapp.tools_integrity_api.network.hasBackendError
import io.paritytech.polkadotapp.tools_integrity_impl.data.integrity.WidevineIntegrityParamsInjector
import kotlinx.coroutines.runBlocking
import okhttp3.Interceptor
import okhttp3.Request
import okhttp3.Response
import retrofit2.Invocation
import java.io.IOException
import java.net.HttpURLConnection
import javax.inject.Inject

class RealWidevineIntegrityInterceptor @Inject constructor(
    private val paramsInjector: WidevineIntegrityParamsInjector,
) : WidevineIntegrityInterceptor {
    override fun intercept(chain: Interceptor.Chain): Response {
        val originalRequest = chain.request()
        if (!originalRequest.needsWidevineIntegrity()) return chain.proceed(originalRequest)

        val firstResponse = chain.proceed(injectParams(originalRequest))
        if (!firstResponse.isDeviceEvidenceInvalid()) return firstResponse
        firstResponse.close()

        val secondResponse = chain.proceed(injectParams(originalRequest))
        if (!secondResponse.isDeviceEvidenceInvalid()) return secondResponse
        secondResponse.close()

        return chain.proceed(originalRequest)
    }

    private fun injectParams(request: Request): Request = runBlocking {
        paramsInjector(request).getOrElse { error ->
            throw IOException("Failed to attach Widevine claim evidence", error)
        }
    }

    private fun Request.needsWidevineIntegrity(): Boolean {
        return tag(Invocation::class.java)
            ?.method()?.annotations?.any { it is CallWithWidevineIntegrity } == true
    }

    private fun Response.isDeviceEvidenceInvalid(): Boolean {
        return hasBackendError(HttpURLConnection.HTTP_FORBIDDEN, BackendErrorCodes.DEVICE_EVIDENCE_INVALID)
    }
}
