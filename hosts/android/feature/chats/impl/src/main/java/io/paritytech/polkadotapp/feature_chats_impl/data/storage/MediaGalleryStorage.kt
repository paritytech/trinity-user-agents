package io.paritytech.polkadotapp.feature_chats_impl.data.storage

import android.content.ContentValues
import android.content.Context
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import dagger.hilt.android.qualifiers.ApplicationContext
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.MediaType
import kotlinx.coroutines.withContext
import java.io.FileNotFoundException
import javax.inject.Inject

class MediaGalleryStorage @Inject constructor(
    @param:ApplicationContext private val context: Context,
    private val coroutineDispatchers: CoroutineDispatchers
) {
    private val contentResolver = context.contentResolver

    // Attachments are stored under generated names, so the resolver may only report application/octet-stream.
    fun mimeTypeOf(uri: Uri, type: MediaType): String {
        return contentResolver.getType(uri)
            ?.takeIf { it.startsWith(MIME_IMAGE_PREFIX) || it.startsWith(MIME_VIDEO_PREFIX) }
            ?: when (type) {
                MediaType.IMAGE -> FALLBACK_IMAGE_MIME_TYPE
                MediaType.VIDEO -> FALLBACK_VIDEO_MIME_TYPE
            }
    }

    suspend fun saveToGallery(source: Uri, type: MediaType): Result<Uri> = withContext(coroutineDispatchers.io) {
        createPendingEntry(source, type).flatMap { target -> fillPendingEntry(source, target) }
    }

    private fun createPendingEntry(source: Uri, type: MediaType): Result<Uri> {
        val collection = when (type) {
            MediaType.IMAGE -> MediaStore.Images.Media.EXTERNAL_CONTENT_URI
            MediaType.VIDEO -> MediaStore.Video.Media.EXTERNAL_CONTENT_URI
        }
        val directory = when (type) {
            MediaType.IMAGE -> Environment.DIRECTORY_PICTURES
            MediaType.VIDEO -> Environment.DIRECTORY_MOVIES
        }
        val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, source.lastPathSegment ?: "${System.currentTimeMillis()}")
            put(MediaStore.MediaColumns.MIME_TYPE, mimeTypeOf(source, type))
            put(MediaStore.MediaColumns.RELATIVE_PATH, "$directory/${albumName()}")
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }

        return contentResolver.insert(collection, values)
            ?.let { Result.success(it) }
            ?: Result.failure(IllegalStateException("MediaStore refused the insert"))
    }

    private fun fillPendingEntry(source: Uri, target: Uri): Result<Uri> {
        return runCatching {
            source.copyContentInto(target)

            contentResolver.update(target, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
            target
        }.onFailure {
            runCatching { contentResolver.delete(target, null, null) }
        }
    }

    private fun Uri.copyContentInto(destination: Uri) {
        contentResolver.openInputStream(this)?.use { input ->
            contentResolver.openOutputStream(destination)?.use { output ->
                input.copyTo(output)
            } ?: throw FileNotFoundException("Cannot open file: $destination")
        } ?: throw FileNotFoundException("Cannot open file: $this")
    }

    private fun albumName(): String {
        return context.applicationInfo.loadLabel(context.packageManager).toString()
    }

    companion object {
        private const val MIME_IMAGE_PREFIX = "image/"
        private const val MIME_VIDEO_PREFIX = "video/"
        private const val FALLBACK_IMAGE_MIME_TYPE = "image/jpeg"
        private const val FALLBACK_VIDEO_MIME_TYPE = "video/mp4"
    }
}
