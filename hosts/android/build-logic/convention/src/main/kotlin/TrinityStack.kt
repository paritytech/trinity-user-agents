import groovy.json.JsonSlurper
import org.gradle.api.GradleException
import org.gradle.api.Project
import org.gradle.api.provider.Provider
import java.io.File
import java.net.URI
import java.util.Base64

/**
 * The build config [buildType] ships, which the `truapi.stackBuildConfig.<buildType>` Gradle property names
 * relative to the core checkout two levels up.
 */
fun Project.stackBuildConfig(buildType: String): Provider<File> {
    val property = "truapi.stackBuildConfig.$buildType"
    // A local, so the lambda captures a file rather than this project.
    val coreDir = rootProject.file("../..")
    return providers.gradleProperty(property).orElse("").map { path ->
        if (path.isEmpty()) {
            throw GradleException("$property is not set: pass the build config this build ships, -P$property=<path>")
        }
        coreDir.resolve(path).also { if (!it.isFile) throw GradleException("$property names $it, which is not a file") }
    }
}

/** The descriptor copy [config] names, which sits beside it. */
fun Project.stackDescriptor(config: Provider<File>): Provider<File> =
    config.zip(fileText(config)) { file, text ->
        val name = (JsonSlurper().parseText(text) as? Map<*, *>)?.get("name")
        file.resolveSibling("$name.json").also {
            if (!it.isFile) throw GradleException("$file names $name, but $it is not a file")
        }
    }

/**
 * The host of the web gateway [descriptor] names, such as `paseo.li` for `https://paseo.li/`. The core reads
 * share links only on this host (`Stack.productShareHost`), so the app claims no other domain for them.
 */
fun Project.stackShareHost(descriptor: Provider<File>): Provider<String> =
    descriptor.zip(fileText(descriptor)) { file, text ->
        val copy = JsonSlurper().parseText(text) as Map<*, *>
        // A signed copy carries the descriptor as a base64 payload.
        val stack = (copy["payload"] as? String)
            ?.let { JsonSlurper().parseText(String(Base64.getDecoder().decode(it))) as Map<*, *> }
            ?: copy
        val gateway = (stack["services"] as? List<*>).orEmpty().filterIsInstance<Map<*, *>>()
            .firstOrNull { it["kind"] == "web-gateway" }
            ?.let { (it["urls"] as? List<*>)?.firstOrNull() as? String }
            ?: throw GradleException("$file names no web-gateway, so the app has no share domain to claim")
        URI(gateway).host
    }

private fun Project.fileText(file: Provider<File>): Provider<String> =
    providers.fileContents(objects.fileProperty().fileProvider(file)).asText
