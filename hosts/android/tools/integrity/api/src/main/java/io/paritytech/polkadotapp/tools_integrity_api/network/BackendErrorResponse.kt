package io.paritytech.polkadotapp.tools_integrity_api.network

import io.paritytech.polkadotapp.common.utils.InformationSize.Companion.kilobytes
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import okhttp3.Response
import retrofit2.HttpException

object BackendErrorCodes {
    const val INTEGRITY_FAILED = "INTEGRITY_FAILED"
    const val ATTESTATION_CRL_UNAVAILABLE = "ATTESTATION_CRL_UNAVAILABLE"
    const val DEVICE_EVIDENCE_INVALID = "DEVICE_EVIDENCE_INVALID"
}

fun Response.hasBackendError(httpCode: Int, errorCode: String): Boolean {
    if (code != httpCode) return false

    val body = runCatching { peekBody(MAX_ERROR_BODY_SIZE.inWholeBytes).string() }.getOrNull() ?: return false
    return body.backendErrorCode() == errorCode
}

fun HttpException.hasBackendError(httpCode: Int, errorCode: String): Boolean {
    if (code() != httpCode) return false

    val body = response()?.errorBody()?.string() ?: return false
    return body.backendErrorCode() == errorCode
}

private fun String.backendErrorCode(): String? {
    return runCatching { backendErrorJson.decodeFromString<BackendErrorResponse>(this) }.getOrNull()?.error
}

private val MAX_ERROR_BODY_SIZE = 64.kilobytes

private val backendErrorJson = Json { ignoreUnknownKeys = true }

@Serializable
private class BackendErrorResponse(
    val error: String?,
)
