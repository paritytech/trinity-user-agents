package io.paritytech.polkadotapp.tools_car_parser

import com.google.protobuf.CodedInputStream
import io.paritytech.polkadotapp.tools_ipfs_api.Cid
import java.io.ByteArrayInputStream
import java.io.InputStream

/** A CAR archive's file tree: archive paths ("/index.html") to their content. */
@JvmInline
value class UnpackedCarArchive(val files: Map<FilePath, FileContent>)

/**
 * Parses a whole CARv1 archive in memory and reconstructs its file tree, without checking blocks against their
 * CIDs. A reference for the streaming [CarParser.unpack], which the app uses.
 */
fun CarParser.parse(carBytes: ByteArray): Result<UnpackedCarArchive> = runCatching {
    val input = CodedInputStream.newInstance(ByteArrayInputStream(carBytes))
    val header = CborHeaderDecoder.decode(input.readRawBytes(input.readRawVarint32()))

    val blocks = mutableMapOf<Cid, BlockData>()
    while (!input.isAtEnd) {
        val blockStream = ByteArrayInputStream(input.readRawBytes(input.readRawVarint32()))
        val cid = Cid.cast(blockStream as InputStream)
        blocks[cid] = blockStream.readBytes()
    }

    require(header.roots.isNotEmpty()) { "CAR archive has no root CIDs" }
    UnpackedCarArchive(UnixFsDecoder.reconstructFileTree(header.roots.first(), blocks))
}
