package io.paritytech.polkadotapp.feature_chats_impl.data.storage

import android.net.Uri
import io.paritytech.polkadotapp.common.data.storage.file.ContentResolver
import io.paritytech.polkadotapp.common.data.storage.file.FileProvider
import io.paritytech.polkadotapp.common.utils.RealCoroutineDispatchers
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.ShareSessionId
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.SharedMedia
import io.paritytech.polkadotapp.feature_chats_impl.share.OwnContentAuthorities
import io.paritytech.polkadotapp.test_shared.whenever
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.mockito.ArgumentMatchers.anyString
import org.mockito.Mockito.mock
import org.mockito.Mockito.verifyNoInteractions
import java.io.File
import java.nio.file.Files

class SharedMediaStorageTest {
    private val root: File = Files.createTempDirectory("shared-media").toFile()
    private val filesDir = File(root, "files").apply { mkdirs() }

    private val contentResolver: ContentResolver = mock(ContentResolver::class.java)
    private val fileProvider: FileProvider = mock(FileProvider::class.java)
    private val ownContentAuthorities: OwnContentAuthorities = mock(OwnContentAuthorities::class.java)

    private val storage = SharedMediaStorage(
        contentResolver = contentResolver,
        fileProvider = fileProvider,
        coroutineDispatchers = RealCoroutineDispatchers(),
        ownContentAuthorities = ownContentAuthorities,
    )

    init {
        whenever(fileProvider.getFileInScopedStorage(anyString())).thenAnswer { File(filesDir, it.getArgument<String>(0)) }
    }

    @After
    fun tearDown() {
        root.deleteRecursively()
    }

    @Test
    fun `discard deletes nothing outside the share directory when the session id walks out of it`() = runBlocking<Unit> {
        val appData = File(root, "databases/wallet.db").apply {
            parentFile?.mkdirs()
            writeText("keep")
        }
        File(filesDir, "uploads/share").mkdirs()

        storage.discard(ShareSessionId("../../.."))

        assertTrue(appData.exists())
    }

    @Test
    fun `discard deletes the session directory when the session id is well formed`() = runBlocking<Unit> {
        val sessionId = ShareSessionId.new()
        val staged = File(filesDir, "uploads/share/${sessionId.value}/0.jpg").apply {
            parentFile?.mkdirs()
            writeText("staged")
        }

        storage.discard(sessionId)

        assertFalse(staged.exists())
    }

    @Test
    fun `stage rejects the source without reading it when it is the app's own content`() = runBlocking<Unit> {
        val source: Uri = mock(Uri::class.java)
        whenever(ownContentAuthorities.isThirdPartyContent(source)).thenReturn(false)

        val staged = storage.stage(ShareSessionId.new(), position = 0, source = source, declaredMimeType = "video/mp4")

        assertEquals(SharedMedia.Rejected(source, SharedMedia.RejectionReason.Unsupported), staged)
        verifyNoInteractions(contentResolver)
    }
}
