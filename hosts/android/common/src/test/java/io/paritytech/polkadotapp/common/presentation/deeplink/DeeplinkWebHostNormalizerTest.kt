package io.paritytech.polkadotapp.common.presentation.deeplink

import com.google.gson.JsonParser
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.truapi.BundledStack
import uniffi.truapi.Stack
import uniffi.truapi.appDeeplinkScheme
import java.io.File

// The core checkout's `stacks/`, where each build config sits beside the descriptor copy it names.
private val STACKS = File(System.getProperty("truapi.stacks"))

// The stack a build config selects, as the core opens it in a build that ships that config.
private fun configuredStack(config: File): Stack {
    val name = JsonParser.parseString(config.readText()).asJsonObject["name"].asString
    val descriptor = File(STACKS, "$name.json").readBytes()
    return Stack.openBundled(BundledStack(config = config.readBytes(), descriptor = descriptor))
}

private val PASEO = configuredStack(File(STACKS, "nightly.build.json"))

// The stack of every build config in `stacks/`: each network a build of the app can run.
private val CONFIGURED_STACKS = STACKS.listFiles { file -> file.name.endsWith(".build.json") }.orEmpty()
    .map(::configuredStack)

class DeeplinkWebHostNormalizerTest {
    @Test
    fun `every network's share domains and the app scheme reach the app through its intent filters`() {
        val manifest = File("../app/src/main/AndroidManifest.xml").readText()
        val hosts = CONFIGURED_STACKS.flatMap { it.productShareHosts() }.flatMap { listOf(it, "*.$it") }
        val schemes = Regex("""android:scheme="([^"]+)"""").findAll(manifest).map { it.groupValues[1] }.toSet()

        hosts.forEach { host -> assertTrue(host, manifest.contains("android:host=\"$host\"")) }
        assertEquals(setOf("https", appDeeplinkScheme()), schemes)
    }

    @Test
    fun `bare app links take the first path segment as their action`() {
        listOf("http", "https").forEach { scheme ->
            assertEquals("pay", bareHostDeeplinkAction(scheme, "dot.li", listOf("pay", "cheque"), PASEO))
        }
    }

    @Test
    fun `bare app links need an action path`() {
        assertNull(bareHostDeeplinkAction("https", "dot.li", emptyList(), PASEO))
    }

    @Test
    fun `only an app link apex host interprets its path as an action`() {
        listOf("pair.dot.li", "example.com").forEach { host ->
            assertNull(bareHostDeeplinkAction("https", host, listOf("pair"), PASEO))
        }
    }

    @Test
    fun `bare app links require a web scheme and host`() {
        listOf("polkadotapp", "file", null).forEach { scheme ->
            assertNull(bareHostDeeplinkAction(scheme, "dot.li", listOf("pair"), PASEO))
        }
        assertNull(bareHostDeeplinkAction("https", null, listOf("pair"), PASEO))
    }

    @Test
    fun `a stack reads its own and Polkadot's share domains and no other`() {
        assertEquals("pair", bareHostDeeplinkAction("https", "paseo.li", listOf("pair"), PASEO))
        assertEquals("pair", bareHostDeeplinkAction("https", "dot.li", listOf("pair"), PASEO))
        assertNull(bareHostDeeplinkAction("https", "testnet.li", listOf("pair"), PASEO))
        assertEquals("browse.paseo", dotProductHost("https", "browse.paseo.li", PASEO))
        assertNull(dotProductHost("https", "browse.testnet.li", PASEO))
    }

    @Test
    fun `a product under Polkadot's share domain is the stack's own product`() {
        assertEquals("browse.paseo", dotProductHost("https", "browse.dot.li", PASEO))
    }
}
