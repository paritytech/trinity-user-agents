package io.paritytech.polkadotapp.feature_chats_impl.share

import android.net.Uri
import io.paritytech.polkadotapp.test_shared.whenever
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.mockito.Mockito.mock

private const val CONTENT = "content"
private const val OWN_AUTHORITY = "io.paritytech.polkadotapp.provider"
private const val MEDIA_AUTHORITY = "com.android.providers.media.documents"
private val OWN_AUTHORITIES = setOf(OWN_AUTHORITY)

class ThirdPartyContentTest {
    @Test
    fun `content is read when another app serves it`() {
        assertTrue(isThirdPartyContent(CONTENT, MEDIA_AUTHORITY, OWN_AUTHORITIES))
    }

    @Test
    fun `content is read when another profile's app serves it behind a user prefix`() {
        assertTrue(isThirdPartyContent(CONTENT, "10@$MEDIA_AUTHORITY", OWN_AUTHORITIES))
    }

    @Test
    fun `content is rejected when our own provider serves it`() {
        assertFalse(isThirdPartyContent(CONTENT, OWN_AUTHORITY, OWN_AUTHORITIES))
    }

    @Test
    fun `content is rejected when our own provider sits behind a user prefix`() {
        assertFalse(isThirdPartyContent(CONTENT, "0@$OWN_AUTHORITY", OWN_AUTHORITIES))
    }

    @Test
    fun `content is rejected when our own provider sits behind several at signs`() {
        assertFalse(isThirdPartyContent(CONTENT, "x@0@$OWN_AUTHORITY", OWN_AUTHORITIES))
    }

    @Test
    fun `a file path is rejected when it has no authority`() {
        assertFalse(isThirdPartyContent("file", null, OWN_AUTHORITIES))
    }

    @Test
    fun `a file path is rejected when it names another authority`() {
        assertFalse(isThirdPartyContent("file", MEDIA_AUTHORITY, OWN_AUTHORITIES))
    }

    @Test
    fun `content is rejected when it has no authority`() {
        assertFalse(isThirdPartyContent(CONTENT, null, OWN_AUTHORITIES))
    }

    @Test
    fun `a uri is rejected when its percent-encoded user prefix points at our own provider`() {
        val uri: Uri = mock()
        whenever(uri.scheme).thenReturn(CONTENT)
        whenever(uri.authority).thenReturn("0@$OWN_AUTHORITY")
        whenever(uri.encodedAuthority).thenReturn("0%40$OWN_AUTHORITY")

        assertFalse(uri.isThirdPartyContent(OWN_AUTHORITIES))
    }
}
