package io.paritytech.polkadotapp.feature_dotns_impl.data.storage

import android.content.Context
import dagger.hilt.android.qualifiers.ApplicationContext
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.File
import java.io.FileOutputStream
import java.io.InputStream
import javax.inject.Inject

class RealDotNsContentStorage @Inject constructor(
    @param:ApplicationContext private val context: Context
) : DotNsContentStorage {
    private val baseDir: File
        get() = File(context.filesDir, DOTNS_DIR)

    private val stagingDir: File
        get() = File(context.filesDir, STAGING_DIR)

    // Content saved without checks, which may hold files of 0 bytes: never served, and deleted on the next save.
    private val uncheckedDir: File
        get() = File(context.filesDir, UNCHECKED_DOTNS_DIR)

    // Saves share one staging folder, and a clear in the middle of a save would let it move a partial archive in.
    private val writeLock = Mutex()

    override suspend fun saveContent(contentHash: String, files: Map<String, ByteArray>) {
        withContext(Dispatchers.IO) {
            val contentPath = File(baseDir, contentHash)
            val isSingleRootFile = files.size == 1 && files.keys.single().removePrefix("/").isEmpty()

            if (isSingleRootFile) {
                // Single root file archive — save as a plain file
                baseDir.mkdirs()
                contentPath.writeBytes(files.values.single())
            } else {
                // Multi-file archive — save as a directory
                contentPath.mkdirs()

                files.forEach { (path, data) ->
                    val relativePath = path.removePrefix("/")
                    if (relativePath.isEmpty()) return@forEach

                    val file = File(contentPath, relativePath)
                    file.parentFile?.mkdirs()
                    if (!file.isDirectory) {
                        file.writeBytes(data)
                    }
                }
            }
        }
    }

    override suspend fun saveContentStreaming(contentHash: ContentHash, write: (CarContentWriter) -> Unit) = writeLock.withLock {
        withContext(Dispatchers.IO) {
            uncheckedDir.deleteRecursively()
            stagingDir.deleteRecursively()
            val stagedPath = File(stagingDir, contentHash)

            try {
                write { path, content -> writeEntry(stagedPath, path, content) }
                baseDir.mkdirs()
                check(stagedPath.renameTo(File(baseDir, contentHash))) { "Could not move content $contentHash into place" }
            } finally {
                stagingDir.deleteRecursively()
            }
        }
    }

    private fun writeEntry(contentPath: File, path: String, content: InputStream) {
        val relativePath = path.removePrefix("/")

        if (relativePath.isEmpty()) {
            // Single root file archive — save as a plain file
            contentPath.parentFile?.mkdirs()
            writeToDisk(contentPath, content)
        } else {
            // Multi-file archive — save as a directory
            contentPath.mkdirs()

            val file = File(contentPath, relativePath)
            require(file.canonicalPath.startsWith(contentPath.canonicalPath + File.separator)) { "Archive entry $path leaves its folder" }
            file.parentFile?.mkdirs()
            if (!file.isDirectory) {
                writeToDisk(file, content)
            }
        }
    }

    // Synced before the folder is moved into place, so a power cut cannot leave it there with files of 0 bytes.
    private fun writeToDisk(file: File, content: InputStream) {
        FileOutputStream(file).use { output ->
            content.copyTo(output)
            output.fd.sync()
        }
    }

    override fun getContentDirectory(contentHash: String): File? {
        val path = File(baseDir, contentHash)
        return if (path.exists()) path else null
    }

    override fun contentExists(contentHash: String): Boolean {
        return File(baseDir, contentHash).exists()
    }

    override suspend fun deleteContent(contentHash: String) {
        withContext(Dispatchers.IO) {
            File(baseDir, contentHash).deleteRecursively()
        }
    }

    override suspend fun deleteAll() = writeLock.withLock {
        withContext(Dispatchers.IO) {
            listOf(baseDir, stagingDir, uncheckedDir).forEach { it.deleteRecursively() }
        }
    }

    companion object {
        private const val DOTNS_DIR = "dotns_verified_content"
        private const val STAGING_DIR = "dotns_staging"
        private const val UNCHECKED_DOTNS_DIR = "dotns_content"
    }
}
