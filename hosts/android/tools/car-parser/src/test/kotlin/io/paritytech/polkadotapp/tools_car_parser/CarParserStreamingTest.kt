package io.paritytech.polkadotapp.tools_car_parser

import com.google.protobuf.ByteString
import io.ipfs.multihash.Multihash
import io.paritytech.polkadotapp.common.utils.blake2b256
import io.paritytech.polkadotapp.tools_car_parser.proto.MerkleDagProto.PBLink
import io.paritytech.polkadotapp.tools_car_parser.proto.MerkleDagProto.PBNode
import io.paritytech.polkadotapp.tools_car_parser.proto.UnixFsProto
import io.paritytech.polkadotapp.tools_ipfs_api.Cid
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.EOFException
import java.io.File
import java.security.MessageDigest

/**
 * Verifies the streaming [CarParser.unpack] reconstructs byte-for-byte the same files as the
 * buffered [CarParser.parse], across the codec/layout shapes the decoder handles.
 */
class CarParserStreamingTest {
    @Test
    fun `unpack matches parse for single file archive`() {
        val file = dagPbBlock(buildFileNode("Hello CAR!".toByteArray()))
        val root = dagPbBlock(buildDirectoryNode(links = listOf("index.html" to file.cid)))

        assertParity(buildCar(root, file))
    }

    @Test
    fun `unpack matches parse for multi-file archive`() {
        val html = dagPbBlock(buildFileNode("<html>hi</html>".toByteArray()))
        val js = dagPbBlock(buildFileNode("alert(1)".toByteArray()))
        val root = dagPbBlock(buildDirectoryNode(links = listOf("index.html" to html.cid, "app.js" to js.cid)))

        assertParity(buildCar(root, html, js))
    }

    @Test
    fun `unpack matches parse for nested directory archive`() {
        val css = dagPbBlock(buildFileNode("body{}".toByteArray()))
        val styles = dagPbBlock(buildDirectoryNode(links = listOf("main.css" to css.cid)))
        val root = dagPbBlock(buildDirectoryNode(links = listOf("styles" to styles.cid)))

        assertParity(buildCar(root, styles, css))
    }

    @Test
    fun `unpack matches parse for raw codec leaf file`() {
        val rawFile = rawBlock("raw file content".toByteArray())
        val root = dagPbBlock(buildDirectoryNode(links = listOf("data.bin" to rawFile.cid)))

        assertParity(buildCar(root, rawFile))
    }

    @Test
    fun `unpack matches parse for chunked file with raw codec chunks`() {
        val chunk1 = rawBlock("chunk-one-data".toByteArray())
        val chunk2 = rawBlock("chunk-two-data".toByteArray())
        val file = dagPbBlock(
            buildChunkedFileNode(
                links = listOf(chunk1.cid, chunk2.cid),
                blockSizes = listOf(chunk1.data.size.toLong(), chunk2.data.size.toLong())
            )
        )
        val root = dagPbBlock(buildDirectoryNode(links = listOf("large.bin" to file.cid)))

        assertParity(buildCar(root, file, chunk1, chunk2))
    }

    // Bulletin addresses what it stores by blake2b-256, so a product built from Bulletin chunks must still unpack.
    @Test
    fun `unpack accepts blocks addressed by blake2b-256`() {
        val content = "stored on bulletin".toByteArray()
        val rawFile = rawBlock(content, Multihash.Type.blake2b_256)
        val root = dagPbBlock(buildDirectoryNode(links = listOf("data.bin" to rawFile.cid)), Multihash.Type.blake2b_256)

        assertArrayEquals(content, unpackToMap(buildCar(root, rawFile))["/data.bin"])
    }

    // A gateway that hands over a file block with other bytes than its CID names, empty ones included,
    // must not get them saved and served as the product: the app has no other way to tell.
    @Test
    fun `unpack rejects a block whose bytes do not hash to its CID`() {
        val rawFile = rawBlock("the real page".toByteArray())
        val root = dagPbBlock(buildDirectoryNode(links = listOf("index.html" to rawFile.cid)))
        val emptied = Block(rawFile.cid, ByteArray(0))

        assertThrows(IllegalArgumentException::class.java) { unpackToMap(buildCar(root, emptied)) }
    }

    // A download cut inside the last block used to unpack that file short, with no error.
    @Test
    fun `unpack rejects a block cut off by the end of the archive`() {
        val rawFile = rawBlock(ByteArray(1_000) { it.toByte() })
        val root = dagPbBlock(buildDirectoryNode(links = listOf("data.bin" to rawFile.cid)))
        val carBytes = buildCar(root, rawFile)

        assertThrows(EOFException::class.java) { unpackToMap(carBytes.copyOfRange(0, carBytes.size - 10)) }
    }

    // Content we cannot check is content we cannot trust.
    @Test
    fun `unpack rejects a block addressed by a hash it cannot check`() {
        val data = "sha1 addressed".toByteArray()
        val sha1Block = Block(Cid.buildCidV1(Cid.Codec.Raw, Multihash.Type.sha1, MessageDigest.getInstance("SHA-1").digest(data)), data)
        val root = dagPbBlock(buildDirectoryNode(links = listOf("data.bin" to sha1Block.cid)))

        assertThrows(IllegalArgumentException::class.java) { unpackToMap(buildCar(root, sha1Block)) }
    }

    @Test
    fun `unpack throws for truncated data`() {
        val root = dagPbBlock(buildDirectoryNode(links = emptyList()))
        val carBytes = buildCar(root)
        val truncated = carBytes.copyOfRange(0, carBytes.size / 2)

        assertThrows(Throwable::class.java) { unpackToMap(truncated) }
    }

    @Test
    fun `unpack throws for empty input`() {
        assertThrows(Throwable::class.java) { unpackToMap(ByteArray(0)) }
    }

    // -- Assertions --

    private fun assertParity(carBytes: ByteArray) {
        val buffered = CarParser.parse(carBytes).getOrThrow().files
        val streamed = unpackToMap(carBytes)

        assertEquals(buffered.keys, streamed.keys)
        buffered.forEach { (path, bytes) -> assertArrayEquals(bytes, streamed[path]) }
    }

    private fun unpackToMap(carBytes: ByteArray): Map<FilePath, FileContent> {
        val tempFile = File.createTempFile("test-car", ".car")
        return try {
            tempFile.writeBytes(carBytes)
            val files = mutableMapOf<FilePath, FileContent>()
            CarParser.unpack(tempFile) { path, content -> files[path] = content.readBytes() }
            files
        } finally {
            tempFile.delete()
        }
    }

    // -- CAR binary construction helpers --

    private class Block(val cid: Cid, val data: BlockData)

    private fun buildCar(root: Block, vararg rest: Block): ByteArray {
        val headerCbor = buildCborHeader(root.cid)

        val out = ByteArrayOutputStream()
        val varint = VarintOutputStream(out)
        varint.writeVarintPrefixed(headerCbor)
        for (block in listOf(root) + rest) {
            varint.writeVarintPrefixed(block.cid.toBytes() + block.data)
        }
        return out.toByteArray()
    }

    private fun buildCborHeader(rootCid: Cid): ByteArray {
        val cidWithPrefix = byteArrayOf(0x00) + rootCid.toBytes()

        val out = ByteArrayOutputStream()
        out.write(0xA2) // map(2)
        out.write(0x67) // text(7)
        out.write("version".toByteArray())
        out.write(0x01) // uint(1)
        out.write(0x65) // text(5)
        out.write("roots".toByteArray())
        out.write(0x81) // array(1)
        if (cidWithPrefix.size < 24) {
            out.write(0x40 + cidWithPrefix.size)
        } else {
            out.write(0x58) // byte string, 1-byte length
            out.write(cidWithPrefix.size)
        }
        out.write(cidWithPrefix)

        return out.toByteArray()
    }

    private class VarintOutputStream(private val out: ByteArrayOutputStream) {
        fun writeVarintPrefixed(data: ByteArray) {
            writeVarint(data.size)
            out.write(data)
        }

        private fun writeVarint(value: Int) {
            var v = value
            while (v > 0x7F) {
                out.write((v and 0x7F) or 0x80)
                v = v ushr 7
            }
            out.write(v and 0x7F)
        }
    }

    // -- Protobuf node construction helpers --

    private fun buildUnixFs(
        type: UnixFsProto.Data.DataType,
        data: ByteArray? = null,
        fileSize: Long? = null,
        blockSizes: List<Long> = emptyList()
    ): BlockData {
        val builder = UnixFsProto.Data.newBuilder().setType(type)
        if (data != null) builder.setData(ByteString.copyFrom(data))
        if (fileSize != null) builder.setFilesize(fileSize)
        blockSizes.forEach { builder.addBlocksizes(it) }
        return builder.build().toByteArray()
    }

    private fun buildFileNode(content: ByteArray): BlockData {
        val unixFsData = buildUnixFs(
            type = UnixFsProto.Data.DataType.File,
            data = content,
            fileSize = content.size.toLong()
        )
        return PBNode.newBuilder()
            .setData(ByteString.copyFrom(unixFsData))
            .build()
            .toByteArray()
    }

    private fun buildDirectoryNode(links: List<Pair<String, Cid>>): BlockData {
        val unixFsData = buildUnixFs(type = UnixFsProto.Data.DataType.Directory)
        val builder = PBNode.newBuilder()
            .setData(ByteString.copyFrom(unixFsData))

        for ((name, cid) in links) {
            builder.addLinks(
                PBLink.newBuilder()
                    .setHash(ByteString.copyFrom(cid.toBytes()))
                    .setName(name)
            )
        }

        return builder.build().toByteArray()
    }

    private fun buildChunkedFileNode(links: List<Cid>, blockSizes: List<Long>): BlockData {
        val unixFsData = buildUnixFs(
            type = UnixFsProto.Data.DataType.File,
            blockSizes = blockSizes
        )
        val builder = PBNode.newBuilder()
            .setData(ByteString.copyFrom(unixFsData))

        for (cid in links) {
            builder.addLinks(PBLink.newBuilder().setHash(ByteString.copyFrom(cid.toBytes())))
        }

        return builder.build().toByteArray()
    }

    private fun dagPbBlock(data: BlockData, hashType: Multihash.Type = Multihash.Type.sha2_256) =
        Block(Cid.buildCidV1(Cid.Codec.DagProtobuf, hashType, digest(hashType, data)), data)

    private fun rawBlock(data: BlockData, hashType: Multihash.Type = Multihash.Type.sha2_256) =
        Block(Cid.buildCidV1(Cid.Codec.Raw, hashType, digest(hashType, data)), data)

    private fun digest(hashType: Multihash.Type, data: ByteArray): ByteArray = when (hashType) {
        Multihash.Type.sha2_256 -> MessageDigest.getInstance("SHA-256").digest(data)
        Multihash.Type.blake2b_256 -> data.blake2b256()
        else -> error("No test digest for $hashType")
    }
}
