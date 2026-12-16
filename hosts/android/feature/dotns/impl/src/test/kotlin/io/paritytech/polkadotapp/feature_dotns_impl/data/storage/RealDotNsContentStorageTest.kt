package io.paritytech.polkadotapp.feature_dotns_impl.data.storage

import android.content.Context
import io.mockk.every
import io.mockk.mockk
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.util.concurrent.CountDownLatch

class RealDotNsContentStorageTest {
    @get:Rule
    val filesDir = TemporaryFolder()

    private val context: Context = mockk()
    private val storage by lazy { RealDotNsContentStorage(context) }

    private val contentHash = "0170122001"

    @Before
    fun setUp() {
        every { context.filesDir } returns filesDir.root
    }

    // Whatever is on disk under a content hash is served as that content from then on. Seen before its last
    // file is written, by the app or after the app is killed, it would be served half empty for good.
    @Test
    fun `content is not served while it is still being written`() = runTest {
        var servedMidway: File? = File("not checked")

        storage.saveContentStreaming(contentHash) { writer ->
            writer.write("/index.html", "<html></html>".byteInputStream())
            servedMidway = storage.getContentDirectory(contentHash)
            writer.write("/app.js", "run()".byteInputStream())
        }

        val served = storage.getContentDirectory(contentHash)!!
        assertEquals(
            listOf(null, "<html></html>", "run()"),
            listOf(servedMidway, File(served, "index.html").readText(), File(served, "app.js").readText()),
        )
    }

    @Test
    fun `an archive that fails to unpack leaves nothing to serve`() = runTest {
        val result = runCatching {
            storage.saveContentStreaming(contentHash) { writer ->
                writer.write("/index.html", "<html></html>".byteInputStream())
                error("block does not hash to its CID")
            }
        }

        assertEquals(listOf(true, null), listOf(result.isFailure, storage.getContentDirectory(contentHash)))
    }

    // Entry names come from whoever published the archive. One that climbs out of the content folder would
    // overwrite the app's own files, its settings among them.
    @Test
    fun `an archive entry cannot write outside its content folder`() = runTest {
        val result = runCatching {
            storage.saveContentStreaming(contentHash) { writer ->
                writer.write("/../../shared_prefs/settings.xml", "<map/>".byteInputStream())
            }
        }

        assertEquals(listOf(true, false), listOf(result.isFailure, File(filesDir.root, "shared_prefs").exists()))
    }

    // Clearing the cache while an archive is written must not leave part of it behind to be moved into place
    // and served as the whole product.
    @Test
    fun `clearing the cache while an archive is written leaves nothing to serve`() = runBlocking {
        val writing = CountDownLatch(1)
        val finishWriting = CountDownLatch(1)
        val save = async(Dispatchers.IO) {
            storage.saveContentStreaming(contentHash) { writer ->
                writer.write("/index.html", "<html></html>".byteInputStream())
                writing.countDown()
                finishWriting.await()
                writer.write("/app.js", "run()".byteInputStream())
            }
        }
        writing.await()
        val clear = async(Dispatchers.IO) { storage.deleteAll() }
        delay(200)
        finishWriting.countDown()
        save.await()
        clear.await()

        assertEquals(null, storage.getContentDirectory(contentHash))
    }

    @Test
    fun `an archive of a single file is served as that file`() = runTest {
        storage.saveContentStreaming(contentHash) { writer -> writer.write("/", "just one file".byteInputStream()) }

        assertEquals("just one file", storage.getContentDirectory(contentHash)!!.readText())
    }

    // Folders written before archives were checked may hold files of 0 bytes, which would be served as a
    // blank page until the product publishes a new version.
    @Test
    fun `content written by an older build is neither served nor kept`() = runTest {
        val unchecked = File(filesDir.root, "dotns_content/$contentHash/index.html").apply {
            parentFile!!.mkdirs()
            createNewFile()
        }
        val servedBeforeSave = storage.getContentDirectory(contentHash)

        storage.saveContentStreaming("0170122002") { writer -> writer.write("/index.html", "<html></html>".byteInputStream()) }

        assertEquals(listOf(null, false), listOf(servedBeforeSave, unchecked.exists()))
    }
}
