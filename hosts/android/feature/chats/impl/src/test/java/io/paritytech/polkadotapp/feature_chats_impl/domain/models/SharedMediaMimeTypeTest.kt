package io.paritytech.polkadotapp.feature_chats_impl.domain.models

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class SharedMediaMimeTypeTest {
    @Test
    fun `provider type is used when it differs from the declared type`() {
        assertEquals("video/mp4", resolve(providerType = "video/mp4", declaredType = "image/jpeg"))
    }

    @Test
    fun `declared type is used when the provider reports generic binary`() {
        assertEquals("image/png", resolve(providerType = "application/octet-stream", declaredType = "image/png"))
    }

    @Test
    fun `extension type is used when the declared type is a wildcard`() {
        assertEquals("image/heic", resolve(providerType = null, declaredType = "image/*", extensionType = "image/heic"))
    }

    @Test
    fun `nothing resolves when only a mixed batch wildcard is known`() {
        assertNull(resolve(providerType = null, declaredType = "*/*"))
    }

    @Test
    fun `non media provider type is rejected even when the sender declared an image`() {
        assertNull(resolve(providerType = "application/pdf", declaredType = "image/jpeg"))
    }

    @Test
    fun `nothing resolves when the provider type is audio`() {
        assertNull(resolve(providerType = "audio/mpeg", declaredType = null))
    }

    private fun resolve(providerType: String?, declaredType: String?, extensionType: String? = null): String? {
        return resolveShareableMimeType(providerType, declaredType, extensionType)
    }
}
