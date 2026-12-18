package io.parity.truapi

import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.truapi.StackFetchAnswer
import uniffi.truapi.StackFetchRequest
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL

/**
 * Send the `GET` [request] describes with the platform's [HttpURLConnection], and return what the server answered for
 * the core to judge. Fails only when no answer could be read.
 *
 * A redirect is the answer, not followed, because the descriptor's URL rules cover only the URL in the stack's link, and
 * no cache answers, because the core keeps the copy itself and sends its ETag.
 */
internal suspend fun downloadStackDescriptor(request: StackFetchRequest): StackFetchAnswer =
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
            connection.answer(request.maxBytes.toLong())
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

private fun HttpURLConnection.answer(maxBytes: Long): StackFetchAnswer {
    val status = responseCode
    if (status < 0) throw IOException("the answer is not an HTTP response")
    return StackFetchAnswer(
        status = status.toUShort(),
        etag = getHeaderField("ETag"),
        location = getHeaderField("Location"),
        // The core reads only a 200's body, so an error page is not waited for.
        body = if (status == HttpURLConnection.HTTP_OK) inputStream.use { it.readPast(maxBytes) } else ByteArray(0),
    )
}

/** Stops once the body passes [maxBytes], since the core refuses a longer one. */
private fun InputStream.readPast(maxBytes: Long): ByteArray {
    val limit = maxBytes + 1
    val body = ByteArrayOutputStream()
    val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
    while (body.size() < limit) {
        val read = read(buffer, 0, minOf(buffer.size.toLong(), limit - body.size()).toInt())
        if (read < 0) break
        body.write(buffer, 0, read)
    }
    return body.toByteArray()
}
