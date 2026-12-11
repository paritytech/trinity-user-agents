package io.parity.truapi

import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.truapi.StackFetchRequest
import uniffi.truapi.StackFetchResponse
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL

/**
 * Fetch the stack's descriptor as [request] describes, with the platform's [HttpURLConnection].
 *
 * Redirects are refused, because the descriptor's URL rules cover only the URL in the stack's link, and no cache
 * answers, because the core keeps the copy itself and sends its ETag.
 */
internal suspend fun downloadStackDescriptor(request: StackFetchRequest): StackFetchResponse =
    withContext(Dispatchers.IO) {
        val connection = URL(request.url).openConnection() as? HttpURLConnection
            ?: throw IOException("${request.url} is not an HTTP URL")
        connection.connectTimeout = SOCKET_TIMEOUT_MILLIS
        connection.readTimeout = SOCKET_TIMEOUT_MILLIS
        connection.instanceFollowRedirects = false
        connection.useCaches = false
        request.ifNoneMatch?.let { connection.setRequestProperty("If-None-Match", it) }
        // A blocked socket read ignores thread interruption, so closing the connection is what ends a fetch the core
        // gave up on.
        val closeOnCancel = launch(start = CoroutineStart.UNDISPATCHED) {
            try {
                awaitCancellation()
            } finally {
                connection.disconnect()
            }
        }
        try {
            connection.descriptorResponse(request)
        } catch (error: IOException) {
            // A fetch the core gave up on fails on its closed connection: report the cancellation instead.
            ensureActive()
            throw error
        } finally {
            closeOnCancel.cancel()
        }
    }

/** As URLSession's default on iOS. It bounds a blocked read should closing the connection not end it. */
private const val SOCKET_TIMEOUT_MILLIS = 60_000

private fun HttpURLConnection.descriptorResponse(request: StackFetchRequest): StackFetchResponse {
    val status = responseCode
    return when {
        status == HttpURLConnection.HTTP_OK ->
            StackFetchResponse.Document(
                bytes = inputStream.use { it.readWithin(request.maxBytes.toLong()) },
                etag = getHeaderField("ETag"),
            )
        // A 304 vouches for the copy whose ETag the request sent, so without one it vouches for none.
        status == HttpURLConnection.HTTP_NOT_MODIFIED && request.ifNoneMatch != null -> StackFetchResponse.NotModified
        else -> throw IOException("the server answered HTTP $status")
    }
}

private fun InputStream.readWithin(maxBytes: Long): ByteArray {
    val body = ByteArrayOutputStream()
    val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
    while (true) {
        val read = read(buffer)
        if (read < 0) return body.toByteArray()
        if (body.size() + read > maxBytes) throw IOException("the body is larger than $maxBytes bytes")
        body.write(buffer, 0, read)
    }
}
