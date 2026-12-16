package io.paritytech.polkadotapp.feature_dotns_impl.data.ipfs

import android.content.Context
import io.ipfs.multihash.Multihash
import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.utils.blake2b256
import io.paritytech.polkadotapp.tools_ipfs_api.Cid
import io.paritytech.polkadotapp.tools_ipfs_api.IpfsContentLookup
import kotlinx.coroutines.test.runTest
import mockwebserver3.MockResponse
import mockwebserver3.MockWebServer
import okhttp3.OkHttpClient
import okio.Buffer
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.ByteArrayOutputStream
import java.security.MessageDigest

class RealCarFetcherTest {
    @get:Rule
    val cacheDir = TemporaryFolder()

    private val server = MockWebServer()
    private val ipfsContentLookup: IpfsContentLookup = mockk()
    private val context: Context = mockk()

    private val directory = dagPbCid(version = 1, digest = sha256("the product's root directory"))

    @Before
    fun setUp() {
        server.start()
        every { context.cacheDir } returns cacheDir.root
        coEvery { ipfsContentLookup.getIpfsLinkFor(any<String>()) } returns Result.success(server.url("/ipfs/content").toString())
    }

    @After
    fun tearDown() {
        server.close()
    }

    // The gateway decides what the archive holds. Unpacked under the address we asked for, an archive of
    // other content would be served as this product for as long as the product keeps that address.
    @Test
    fun `a directory archive rooted at other content is refused and not left on disk`() = runTest {
        serve(NOT_AN_ARCHIVE, carRootedAt(dagPbCid(version = 1, digest = sha256("some other directory"))))

        val result = fetcher().fetchCarToFile(directory.toBytes()) { _, _ -> }

        assertEquals(listOf(true, 0), listOf(result.isFailure, cacheDir.root.listFiles()!!.size))
    }

    // A gateway may name the root with a CIDv0 where we asked with a CIDv1; both address the same content.
    @Test
    fun `a directory archive rooted at the requested content is accepted under either CID version`() = runTest {
        serve(NOT_AN_ARCHIVE, carRootedAt(dagPbCid(version = 0, digest = directory.hash)))

        val result = fetcher().fetchCarToFile(directory.toBytes()) { _, _ -> }

        assertEquals(true, result.isSuccess)
    }

    // Which branch the fetcher takes is the gateway's choice: an archive in answer to the plain request for a
    // directory must be held to the same root as the directory export.
    @Test
    fun `an archive answering the plain request for a directory is refused unless rooted at it`() = runTest {
        val elsewhere = carRootedAt(dagPbCid(version = 1, digest = sha256("some other directory")))
        serve(elsewhere, elsewhere, carRootedAt(directory))

        val refused = fetcher().fetchCarToFile(directory.toBytes()) { _, _ -> }
        val accepted = fetcher().fetchCarToFile(directory.toBytes()) { _, _ -> }

        assertEquals(listOf(true, true, 1), listOf(refused.isFailure, accepted.isSuccess, cacheDir.root.listFiles()!!.size))
    }

    // `ipfs add site.car` stores a site as one CAR file under a dag-pb CID, which dotli also opens. The gateway's
    // plain answer is that file's bytes, and only the file's own DAG, rooted at the CID, can vouch for them.
    @Test
    fun `a CAR uploaded as a file under a dag-pb CID is taken from that file's own DAG`() = runTest {
        val uploaded = carRootedAt(directory)
        val fileNode = unixFsFileNode(uploaded)
        val file = dagPbCid(version = 1, digest = MessageDigest.getInstance("SHA-256").digest(fileNode))
        serve(uploaded, carRootedAt(file, block = fileNode))

        val result = fetcher().fetchCarToFile(file.toBytes()) { _, _ -> }

        assertArrayEquals(uploaded, result.getOrThrow().readBytes())
    }

    // An archive uploaded to Bulletin as a file is addressed by the hash of its bytes, so those bytes are
    // all there is to check it against.
    @Test
    fun `an uploaded archive is refused unless its bytes hash to the raw address it was asked by`() = runTest {
        val uploaded = carRootedAt(directory)
        val other = carRootedAt(dagPbCid(version = 1, digest = sha256("another upload")))
        val address = Cid.buildCidV1(Cid.Codec.Raw, Multihash.Type.blake2b_256, uploaded.blake2b256())
        serve(uploaded)
        serve(other)

        val accepted = fetcher().fetchCarToFile(address.toBytes()) { _, _ -> }
        val refused = fetcher().fetchCarToFile(address.toBytes()) { _, _ -> }

        assertEquals(listOf(true, true, 1), listOf(accepted.isSuccess, refused.isFailure, cacheDir.root.listFiles()!!.size))
    }

    private fun fetcher() = RealCarFetcher(context, OkHttpClient(), ipfsContentLookup)

    private fun serve(vararg bodies: ByteArray) = bodies.forEach { body ->
        server.enqueue(MockResponse.Builder().body(Buffer().write(body)).build())
    }

    private fun dagPbCid(version: Long, digest: ByteArray) = Cid(version, Cid.Codec.DagProtobuf, Multihash.Type.sha2_256, digest)

    private fun sha256(text: String) = MessageDigest.getInstance("SHA-256").digest(text.toByteArray())

    // A UnixFS file node holding [content] inline, as a dag-pb block.
    private fun unixFsFileNode(content: ByteArray): ByteArray {
        val unixFs = byteArrayOf(0x08, 0x02, 0x12) + varint(content.size) + content + byteArrayOf(0x18) + varint(content.size)
        return byteArrayOf(0x0A) + varint(unixFs.size) + unixFs
    }

    private fun varint(value: Int): ByteArray = ByteArrayOutputStream().apply {
        var rest = value
        while (rest >= 0x80) {
            write((rest and 0x7F) or 0x80)
            rest = rest ushr 7
        }
        write(rest)
    }.toByteArray()

    // The fetcher reads no further than the header unless it unpacks [block], the root's own.
    private fun carRootedAt(root: Cid, block: ByteArray? = null): ByteArray {
        val rootBytes = byteArrayOf(0x00) + root.toBytes()
        val header = ByteArrayOutputStream().apply {
            write(0xA2)
            write(0x67)
            write("version".toByteArray())
            write(0x01)
            write(0x65)
            write("roots".toByteArray())
            write(0x81)
            write(0xD8)
            write(0x2A)
            write(0x58)
            write(rootBytes.size)
            write(rootBytes)
        }.toByteArray()
        val rootBlock = block?.let { varint(root.toBytes().size + it.size) + root.toBytes() + it } ?: ByteArray(0)
        return byteArrayOf(header.size.toByte()) + header + rootBlock
    }

    private companion object {
        val NOT_AN_ARCHIVE = "<html>a gateway directory listing</html>".toByteArray()
    }
}
