package io.paritytech.polkadotapp.feature_dotns_impl.data.storage

import io.paritytech.polkadotapp.common.utils.HexString
import io.paritytech.polkadotapp.tools_car_parser.FilePath
import java.io.File
import java.io.InputStream

typealias ContentHash = HexString

/** Sink the streaming CAR unpack pushes each reassembled file into. */
fun interface CarContentWriter {
    fun write(path: FilePath, content: InputStream)
}
interface DotNsContentStorage {
    /**
     * Streams an unpacked archive to disk by running [write], which drives the CAR unpack and pushes each
     * file into the supplied [CarContentWriter]. A single-file archive is saved as that file, any other as a
     * directory. The content is written aside and synced to disk, and only then moved to
     * where [getContentDirectory] finds it, so that never returns a half-written archive. If [write] throws,
     * nothing is kept.
     */
    suspend fun saveContentStreaming(contentHash: ContentHash, write: (CarContentWriter) -> Unit)

    fun getContentDirectory(contentHash: ContentHash): File?

    fun contentExists(contentHash: ContentHash): Boolean

    suspend fun deleteContent(contentHash: ContentHash)

    suspend fun deleteAll()
}
