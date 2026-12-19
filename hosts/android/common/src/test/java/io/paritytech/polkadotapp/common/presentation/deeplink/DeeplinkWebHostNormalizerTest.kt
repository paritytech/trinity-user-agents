package io.paritytech.polkadotapp.common.presentation.deeplink

import com.google.gson.JsonParser
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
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

class DeeplinkWebHostNormalizerTest {
    @Test
    fun `the app claims web links only on the share host its build fills in`() {
        val manifest = File("../app/src/main/AndroidManifest.xml").readText()
        val webHosts = Regex("""<intent-filter.*?</intent-filter>""", RegexOption.DOT_MATCHES_ALL).findAll(manifest)
            .map { it.value }
            .filter { "android:scheme=\"https\"" in it }
            .flatMap { filter -> Regex("""android:host="([^"]+)"""").findAll(filter).map { it.groupValues[1] } }
            .toSet()
        val schemes = Regex("""android:scheme="([^"]+)"""").findAll(manifest).map { it.groupValues[1] }.toSet()

        assertEquals(setOf("\${shareHost}", "*.\${shareHost}"), webHosts)
        assertEquals(setOf("https", appDeeplinkScheme()), schemes)
    }

    @Test
    fun `bare app links take the first path segment as their action`() {
        listOf("http", "https").forEach { scheme ->
            assertEquals("pay", bareHostDeeplinkAction(scheme, "paseo.li", listOf("pay", "cheque"), PASEO))
        }
    }

    @Test
    fun `bare app links need an action path`() {
        assertNull(bareHostDeeplinkAction("https", "paseo.li", emptyList(), PASEO))
    }

    @Test
    fun `only an app link apex host interprets its path as an action`() {
        listOf("pair.paseo.li", "example.com").forEach { host ->
            assertNull(bareHostDeeplinkAction("https", host, listOf("pair"), PASEO))
        }
    }

    @Test
    fun `bare app links require a web scheme and host`() {
        listOf("polkadotapp", "file", null).forEach { scheme ->
            assertNull(bareHostDeeplinkAction(scheme, "paseo.li", listOf("pair"), PASEO))
        }
        assertNull(bareHostDeeplinkAction("https", null, listOf("pair"), PASEO))
    }

    @Test
    fun `a stack reads share links only on its own gateway`() {
        assertEquals("pair", bareHostDeeplinkAction("https", "paseo.li", listOf("pair"), PASEO))
        assertNull(bareHostDeeplinkAction("https", "dot.li", listOf("pair"), PASEO))
        assertEquals(
            "${appDeeplinkScheme()}://browse.paseo/a?x=1",
            productDeeplink("https", "https://browse.paseo.li/a?x=1", PASEO),
        )
        assertNull(productDeeplink("https", "https://browse.dot.li/a", PASEO))
        assertNull(productDeeplink("https", "https://browse.testnet.li/a", PASEO))
    }

    @Test
    fun `a direct dotNS link opens the product the stack serves`() {
        assertEquals(
            "${appDeeplinkScheme()}://game.paseo/a?x=1",
            productDeeplink("https", "https://game.dot/a?x=1", PASEO),
        )
    }

    @Test
    fun `a name of several labels in the gateway path is a product, not an action`() {
        assertEquals(
            "${appDeeplinkScheme()}://app.dim2.paseo/play",
            productDeeplink("https", "https://paseo.li/app.dim2/play", PASEO),
        )
        assertNull(productDeeplink("https", "https://paseo.li/pair", PASEO))
        assertNull(bareHostDeeplinkAction("https", "paseo.li", listOf("app.dim2.dot", "play"), PASEO))
    }
}
