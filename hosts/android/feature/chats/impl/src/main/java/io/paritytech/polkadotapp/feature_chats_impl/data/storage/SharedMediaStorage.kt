package io.paritytech.polkadotapp.feature_chats_impl.data.storage

import android.net.Uri
import android.webkit.MimeTypeMap
import io.paritytech.polkadotapp.common.data.storage.file.ContentResolver
import io.paritytech.polkadotapp.common.data.storage.file.FileProvider
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.InformationSize
import io.paritytech.polkadotapp.common.utils.InformationSize.Companion.bytes
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ShareSessionId
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.SharedMedia
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.isImageMimeType
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.resolveShareableMimeType
import io.paritytech.polkadotapp.feature_chats_impl.share.OwnContentAuthorities
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException
import javax.inject.Inject

private const val SHARE_DIRECTORY = "$UPLOADS_DIRECTORY/share"
private const val FALLBACK_EXTENSION = "bin"
private const val CLAIMED_SHARE_PREFIX = "share-"

// Items are copied at once because the sender's read grant can end before the user picks a chat.
class SharedMediaStorage @Inject constructor(
    private val contentResolver: ContentResolver,
    private val fileProvider: FileProvider,
    private val coroutineDispatchers: CoroutineDispatchers,
    private val ownContentAuthorities: OwnContentAuthorities,
) {
    suspend fun stage(
        sessionId: ShareSessionId,
        position: Int,
        source: Uri,
        declaredMimeType: String?,
    ): SharedMedia = withContext(coroutineDispatchers.io) {
        if (!ownContentAuthorities.isThirdPartyContent(source)) {
            return@withContext SharedMedia.Rejected(source, SharedMedia.RejectionReason.Unsupported)
        }

        val mimeType = resolveShareableMimeType(
            providerType = contentResolver.queryMimeType(source),
            declaredType = declaredMimeType,
            extensionType = source.extensionMimeType(),
        ) ?: return@withContext SharedMedia.Rejected(source, SharedMedia.RejectionReason.Unsupported)

        val declaredSize = contentResolver.querySize(source)
        if (declaredSize != null && declaredSize > MAX_ATTACHMENT_SIZE) {
            return@withContext SharedMedia.Rejected(source, SharedMedia.RejectionReason.TooLarge(MAX_ATTACHMENT_SIZE))
        }

        val target = runCancellableCatching { stagedFile(sessionId, position, mimeType) }
            .logFailure("SharedMediaStorage.stage")
            .getOrElse { return@withContext SharedMedia.Rejected(source, SharedMedia.RejectionReason.Unreadable) }

        val copiedSize = runCancellableCatching { copyUpToLimit(source, target) }
            .logFailure("SharedMediaStorage.stage")
            .getOrElse { return@withContext SharedMedia.Rejected(source, SharedMedia.RejectionReason.Unreadable) }
        val stagedUri = fileProvider.uriOf(target)

        when {
            copiedSize > MAX_ATTACHMENT_SIZE -> {
                target.delete()
                SharedMedia.Rejected(source, SharedMedia.RejectionReason.TooLarge(MAX_ATTACHMENT_SIZE))
            }

            copiedSize == InformationSize.ZERO || !stagedUri.isDecodable(mimeType) -> {
                target.delete()
                SharedMedia.Rejected(source, SharedMedia.RejectionReason.Unreadable)
            }

            else -> SharedMedia.Ready(
                source = source,
                position = position,
                stagedUri = stagedUri,
                mimeType = mimeType,
                size = copiedSize,
            )
        }
    }

    // A claimed item lives outside its session, so discard() leaves it to the upload and a retried send still finds it.
    suspend fun claim(sessionId: ShareSessionId, media: SharedMedia.Ready): Result<Uri> = withContext(coroutineDispatchers.io) {
        runCancellableCatching {
            val extension = media.mimeType.fileExtension()
            val staged = stagedFile(sessionId, media.position, media.mimeType)
            val claimed = fileProvider.getFileInScopedStorage("$UPLOADS_DIRECTORY/$CLAIMED_SHARE_PREFIX${sessionId.directoryName()}-${media.position}.$extension")

            staged to claimed
        }.flatMap { (staged, claimed) ->
            when {
                staged.exists() && !staged.renameTo(claimed) -> Result.failure(IOException("Cannot claim staged item: $staged"))
                !claimed.exists() -> Result.failure(FileNotFoundException("Staged item is gone: $staged"))
                else -> runCancellableCatching { fileProvider.uriOf(claimed) }
            }
        }
    }

    // A session the process died in never reaches discard(), so the next share clears it.
    suspend fun discardOtherSessions(sessionId: ShareSessionId) {
        withContext(coroutineDispatchers.io) {
            runCancellableCatching {
                sharesDirectory().listFiles()
                    ?.filter { it.name != sessionId.value }
                    ?.forEach { it.deleteRecursively() }
            }.logFailure("SharedMediaStorage.discardOtherSessions")
        }
    }

    suspend fun discard(sessionId: ShareSessionId) {
        withContext(coroutineDispatchers.io) {
            runCancellableCatching { sessionDirectory(sessionId).deleteRecursively() }
                .logFailure("SharedMediaStorage.discard")
        }
    }

    // The declared size is missing or wrong for some providers, so the copy enforces the limit itself.
    private suspend fun copyUpToLimit(source: Uri, target: File): InformationSize {
        val limitBytes = MAX_ATTACHMENT_SIZE.inWholeBytes
        var copiedBytes = 0L

        val input = contentResolver.openInputStream(source) ?: throw FileNotFoundException("Cannot open shared item: $source")

        try {
            input.use {
                target.outputStream().use { output ->
                    val buffer = ByteArray(DEFAULT_BUFFER_SIZE)

                    while (copiedBytes <= limitBytes) {
                        currentCoroutineContext().ensureActive()

                        val read = input.read(buffer)
                        if (read < 0) break

                        output.write(buffer, 0, read)
                        copiedBytes += read
                    }
                }
            }
        } catch (error: Throwable) {
            target.delete()
            throw error
        }

        return copiedBytes.bytes
    }

    private fun stagedFile(sessionId: ShareSessionId, position: Int, mimeType: String): File {
        return fileProvider.getFileInScopedStorage("$SHARE_DIRECTORY/${sessionId.directoryName()}/$position.${mimeType.fileExtension()}")
    }

    private fun sessionDirectory(sessionId: ShareSessionId): File {
        return fileProvider.getFileInScopedStorage("$SHARE_DIRECTORY/${sessionId.directoryName()}")
    }

    // The payload is not guaranteed to come from MediaShareReader, so an id we did not generate must never become a path.
    private fun ShareSessionId.directoryName(): String {
        require(isWellFormed) { "Not a share session id: $value" }
        return value
    }

    private fun sharesDirectory(): File {
        return fileProvider.getFileInScopedStorage(SHARE_DIRECTORY)
    }

    private fun String.fileExtension(): String {
        return MimeTypeMap.getSingleton().getExtensionFromMimeType(this) ?: FALLBACK_EXTENSION
    }

    // An image that cannot be decoded would still be sent, as an empty message.
    private fun Uri.isDecodable(mimeType: String): Boolean {
        if (!isImageMimeType(mimeType)) return true

        val imageSize = runCatching { contentResolver.getImageSize(this) }
            .logFailure("SharedMediaStorage.isDecodable")
            .getOrNull() ?: return false
        return imageSize.width > 0 && imageSize.height > 0
    }

    private fun Uri.extensionMimeType(): String? {
        val extension = MimeTypeMap.getFileExtensionFromUrl(toString()).takeIf { it.isNotEmpty() } ?: return null
        return MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension.lowercase())
    }
}
