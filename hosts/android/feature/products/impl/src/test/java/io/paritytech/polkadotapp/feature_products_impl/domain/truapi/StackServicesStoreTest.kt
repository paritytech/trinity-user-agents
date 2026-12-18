package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import android.content.Context
import android.util.Log
import io.mockk.every
import io.mockk.mockk
import io.mockk.spyk
import io.mockk.verify
import io.paritytech.polkadotapp.test_shared.TestCoroutineDispatchers
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.test.runTest
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import timber.log.Timber
import uniffi.truapi.StackServices
import java.io.File
import java.util.concurrent.Executors

private val SERVICES = StackServices(
    chains = emptyList(),
    hopNodes = emptyList(),
    dub = "https://dub.example/",
    turn = "https://turn.example/",
    ipfsGateway = "https://ipfs.example/ipfs/",
    dotnsContentResolver = ByteArray(20) { 0x11 },
    dotnsRegistry = ByteArray(20) { 0x10 },
    accountDataStore = ByteArray(20) { 0x12 },
    coinageInstance = 3u,
    paymentAsset = null,
)

class StackServicesStoreTest {
    @get:Rule
    val tempFolder = TemporaryFolder()

    private val inPlace = TestCoroutineDispatchers(Dispatchers.Unconfined)
    private val logLines = spyk(LogLines())

    @Before
    fun plantLogLines() = Timber.plant(logLines)

    @After
    fun uprootLogLines() = Timber.uproot(logLines)

    // Features such as Coinage capture what they read when they start, and each runtime checks the copy it starts from
    // against the services the app read, so every reader in a launch gets the answer of one read.
    @Test
    fun `the services are read once per launch`() = runTest {
        var reads = 0
        val store = StackServicesStore(
            read = {
                reads++
                SERVICES
            },
            inPlace,
            databaseDirectory = { tempFolder.root.path },
        )

        val answers = listOf(store.services().getOrNull(), store.services().getOrNull())

        assertEquals(Pair(listOf(SERVICES, SERVICES), 1), Pair(answers, reads))
    }

    // Another read in the same launch reads the same stack, so the launch keeps the failure, and the splash shows it.
    @Test
    fun `a failed read leaves the launch without services`() = runTest {
        var reads = 0
        val refused = IllegalStateException("stack descriptor names no ipfs-gateway service")
        val store = StackServicesStore(
            read = {
                reads++
                throw refused
            },
            inPlace,
            databaseDirectory = { tempFolder.root.path },
        )

        val answers = listOf(store.services().exceptionOrNull(), store.services().exceptionOrNull())

        assertEquals(Pair(listOf(refused, refused), 1), Pair(answers, reads))
    }

    // A launch that cannot read its services stops on the splash, which only a line that leaves the device reveals.
    @Test
    fun `a failed read is reported once by the error's type`() = runTest {
        val store = StackServicesStore(
            read = { throw IllegalStateException("stack descriptor names no dub service") },
            inPlace,
            databaseDirectory = { tempFolder.root.path },
        )

        store.services()
        store.services()

        verify(exactly = 1) {
            logLines.log(
                Log.ERROR,
                StackServicesStore.UNREADABLE_TAG,
                "${StackServicesStore.UNREADABLE_MESSAGE}: java.lang.IllegalStateException",
                null,
            )
        }
    }

    // The first read opens the core database, and the splash asks for the services from the main thread.
    @Test
    fun `the first read runs on the IO dispatcher`() = runTest {
        val ioDispatcher = Executors.newSingleThreadExecutor { Thread(it, IO_THREAD) }.asCoroutineDispatcher()
        var readOn: String? = null
        val store = StackServicesStore(
            read = {
                readOn = Thread.currentThread().name
                SERVICES
            },
            mockk { every { io } returns ioDispatcher },
            databaseDirectory = { tempFolder.root.path },
        )

        ioDispatcher.use { store.services() }

        assertEquals(IO_THREAD, readOn)
    }

    // The core keeps what it read of the payment asset in its database, so a chain config written from anywhere else
    // would keep the asset as Remote Config lists it for the whole launch.
    @Test
    fun `a chain config takes the payment asset from the core database`() = runTest {
        val launched = mockk<StackServices> {
            every { chainConfig(any(), any()) } answers { "${firstArg<String>()} with the asset kept in ${secondArg<String>()}" }
        }
        val store = StackServicesStore(read = { launched }, inPlace, databaseDirectory = { "/core-database" })

        assertEquals("[] with the asset kept in /core-database", store.chainConfig("[]"))
    }

    // A chain config opens the core database, and the chain sync asks for it from a shared thread.
    @Test
    fun `a chain config is written on the IO dispatcher`() = runTest {
        val ioDispatcher = Executors.newSingleThreadExecutor { Thread(it, IO_THREAD) }.asCoroutineDispatcher()
        var writtenOn: String? = null
        val launched = mockk<StackServices> {
            every { chainConfig(any(), any()) } answers {
                writtenOn = Thread.currentThread().name
                "[]"
            }
        }
        val store = StackServicesStore(
            read = { launched },
            mockk { every { io } returns ioDispatcher },
            databaseDirectory = { "/core-database" },
        )

        ioDispatcher.use { store.chainConfig("[]") }

        assertEquals(IO_THREAD, writtenOn)
    }

    // An app that cannot read its stack services still syncs the chains Remote Config lists.
    @Test
    fun `without services the chain config stays as Remote Config has it`() = runTest {
        val store = StackServicesStore(
            read = { throw IllegalStateException("no stack") },
            inPlace,
            databaseDirectory = { "/core-database" },
        )

        assertEquals("[]", store.chainConfig("[]"))
    }

    // On a fresh install the app runs on the stack this build ships, which must name every service the app calls, as
    // URLs the app can call.
    @Test
    fun `a fresh install gets every service the app needs`() {
        val services = TrUAPIStack.launchServices(context())

        val unusable = listOf(services.dub, services.turn, services.ipfsGateway).filter { it.toHttpUrlOrNull() == null }

        assertEquals(emptyList<String>(), unusable)
    }

    private fun context(): Context = mockk {
        every { noBackupFilesDir } returns tempFolder.root
        // The stack assets this build type ships.
        every { assets.open(any()) } answers {
            File(System.getProperty("truapi.stackAssets"), firstArg<String>()).inputStream()
        }
    }

    private open class LogLines : Timber.Tree() {
        public override fun log(priority: Int, tag: String?, message: String, t: Throwable?) = Unit
    }

    private companion object {
        const val IO_THREAD = "stack-services-io"
    }
}
