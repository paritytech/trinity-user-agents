package io.parity.truapi

import uniffi.truapi_provider.ChainCloseReason
import uniffi.truapi_provider.ChainMessageListener
import uniffi.truapi_provider.ChainProviderException
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger
import kotlin.random.Random
import uniffi.truapi_provider.ChainConnection

/**
 * Resolves a 32-byte chain genesis hash to its JSON-RPC WebSocket endpoints, in
 * no order of preference. Return an empty list for an unknown genesis; the core
 * surfaces that as a per-chain failure.
 *
 * Called on the core's dispatcher thread, so implementations must answer from
 * memory and never block.
 */
fun interface ChainEndpointResolver {
    fun urlsFor(genesisHash: ByteArray): List<String>
}

/**
 * Serves the core's `chainConnect`, `chainSend` and `chainClose` through
 * truapi-provider, delivering inbound events to the callbacks set via [attach].
 * A chain [lightClient] serves goes to it. Every other chain goes to remote
 * nodes, each dial building a [ChainProvider] for that one node, so no request
 * can reach a node the resolver did not name.
 *
 * A chain's endpoints have no order of preference. The first connection to a
 * chain starts at a random endpoint, so the users of a chain spread over all of
 * them. Each later connection starts one endpoint further on, so a reconnect
 * after a drop starts at another node unless the chain has fewer endpoints than
 * the connections opened since.
 *
 * An endpoint that fails before it ever opens is treated as a dead node rather
 * than a dead connection: the next candidate is tried under the same connection
 * id, so the core sees one connection attempt regardless of how many nodes it
 * took. Once a socket has opened, a later close is reported as such; the
 * provider never reconnects on its own.
 *
 * The provider's sockets bypass the app's network security config, so a `ws://`
 * endpoint is dialled only when [cleartextPermitted] allows its host.
 */
class CoreChainConnections(
    private val resolver: ChainEndpointResolver,
    private val lightClient: LightClient? = null,
    private val cleartextPermitted: (host: String) -> Boolean = ::systemPermitsCleartext,
    private val onLog: (message: String) -> Unit = {},
    private val firstEndpoint: (endpointCount: Int) -> Int = { Random.nextInt(it) },
) {
    private class EventSink(
        val onResponse: (connectionId: UInt, frame: String) -> Unit,
        val onClosed: (connectionId: UInt) -> Unit,
    )

    private val nextId = AtomicInteger(1)
    private val connections = ConcurrentHashMap<UInt, Connection>()
    private val nextStarts = ConcurrentHashMap<String, AtomicInteger>()

    // Set via attach() rather than the constructor because the consumer usually
    // exists only after the provider. Cleared by detach() so callbacks that race
    // with teardown stop being delivered.
    @Volatile
    private var sink: EventSink? = null

    /** Sets where inbound frames and closes go. Call before any chain traffic. */
    fun attach(
        onResponse: (connectionId: UInt, frame: String) -> Unit,
        onClosed: (connectionId: UInt) -> Unit,
    ) {
        this.sink = EventSink(onResponse, onClosed)
    }

    /**
     * Stops delivering connection events. Call together with [closeAll] during
     * teardown, before the consumer is closed.
     */
    fun detach() {
        this.sink = null
    }

    /**
     * Opens a connection for [genesisHash] and returns its id at once; the node
     * is dialled in the background and requests sent meanwhile are held until it
     * answers. Null when the genesis is unsupported.
     */
    fun connect(genesisHash: ByteArray): UInt? {
        val light = lightClient?.takeIf { it.serves(genesisHash) }
        val urls = resolver.urlsFor(genesisHash)
        if (light == null && urls.isEmpty()) {
            onLog("chain ${genesisHash.toHexString()} has no host-managed connection; unsupported")
            return null
        }

        val id = nextId.getAndIncrement().toUInt()
        val connection = Connection(id, genesisHash, startingAtNext(genesisHash, urls), light)
        // Registered before dialling so a close that lands mid-dial finds it.
        connections[id] = connection
        dialler.execute(connection::dial)
        return id
    }

    private fun startingAtNext(genesisHash: ByteArray, urls: List<String>): List<String> {
        if (urls.isEmpty()) return urls
        val nextStart = nextStarts.getOrPut(genesisHash.toHexString()) { AtomicInteger(firstEndpoint(urls.size)) }
        val start = Math.floorMod(nextStart.getAndIncrement(), urls.size)
        return urls.drop(start) + urls.take(start)
    }

    fun send(connectionId: UInt, request: String) {
        val connection = connections[connectionId]
        if (connection == null) {
            onLog("chainSend to unknown/closed connection $connectionId")
            return
        }
        connection.send(request)
    }

    /** Closes a connection the core asked to close; the core already knows. */
    fun close(connectionId: UInt) {
        connections.remove(connectionId)?.close(notifyCore = false)
    }

    /**
     * Closes every connection on the host's initiative, e.g. going to
     * background. Unlike [close] this reports each one back to the core, which
     * would otherwise keep treating them as live and never re-dial.
     */
    fun closeAll() {
        if (connections.isNotEmpty()) onLog("closing ${connections.size} chain connections")
        connections.keys.toList().forEach { id ->
            connections.remove(id)?.close(notifyCore = true)
        }
    }

    // A callback can still throw if its consumer was destroyed between the
    // sink read and the call (a closed NativeTrUApiCore throws
    // IllegalStateException), so swallow rather than fail the provider's pump.
    private fun notifyResponse(id: UInt, text: String) {
        val s = sink ?: return
        runCatching { s.onResponse(id, text) }
            .onFailure { onLog("onResponse after teardown: $it") }
    }

    private fun notifyClosed(id: UInt) {
        val s = sink ?: return
        runCatching { s.onClosed(id) }
            .onFailure { onLog("onClosed after teardown: $it") }
    }

    /**
     * One logical chain connection, opened on [light] when it serves the chain,
     * otherwise on the first of [urls] that answers. Sends arrive on the core's
     * thread while dials and inbound events run on others, so all state changes
     * happen under [lock].
     */
    private inner class Connection(
        private val id: UInt,
        private val genesisHash: ByteArray,
        private val urls: List<String>,
        private val light: LightClient?,
    ) : ChainMessageListener {
        private val lock = Any()
        private var state = State.CONNECTING
        private var socket: ChainConnection? = null
        private val pending = ArrayList<String>()

        @Volatile
        private var dialledUrl: String? = null

        fun dial() {
            val opened = if (light != null) openOnLightClient(light) else openOnFirstNode()
            if (opened == null) {
                finish()
                return
            }
            if (!adopt(opened)) {
                opened.disconnect()
                opened.destroy()
            }
        }

        private fun openOnLightClient(light: LightClient): ChainConnection? {
            dialledUrl = LIGHT_CLIENT
            onLog("chain connection $id dialling $LIGHT_CLIENT")
            return try {
                light.connect(genesisHash, this).also { onLog("chain connection $id open on $LIGHT_CLIENT") }
            } catch (error: ChainProviderException) {
                onLog("chain connection $id failed on $LIGHT_CLIENT: ${error.describe()}")
                null
            }
        }

        private fun openOnFirstNode(): ChainConnection? {
            for (url in urls) {
                if (synchronized(lock) { state == State.FINISHED }) return null
                dialledUrl = url
                onLog("chain connection $id dialling $url")
                val opened = try {
                    dialRpcNode(genesisHash, url, this, cleartextPermitted)
                } catch (refused: CleartextNotPermittedException) {
                    onLog("chain connection $id skipped $url: cleartext traffic is not permitted to its host")
                    continue
                } catch (error: ChainProviderException) {
                    onLog("chain connection $id failed on $url: ${error.describe()}")
                    continue
                }
                onLog("chain connection $id open on $url")
                return opened
            }
            return null
        }

        private fun adopt(opened: ChainConnection): Boolean = synchronized(lock) {
            if (state == State.FINISHED) return false
            state = State.OPEN
            socket = opened
            pending.forEach(opened::send)
            pending.clear()
            true
        }

        fun send(request: String) = synchronized(lock) {
            when (state) {
                State.CONNECTING -> pending.add(request)
                State.OPEN -> socket?.send(request)
                State.FINISHED -> Unit
            }
        }

        /**
         * @param notifyCore whether to tell the core the connection is gone.
         * False when the core asked for the close, true when the host decided.
         */
        fun close(notifyCore: Boolean) {
            val closing = markFinished() ?: return
            closing.socket?.let { socket ->
                socket.disconnect()
                socket.destroy()
            }
            if (notifyCore) notifyClosed(id)
        }

        override fun onMessage(message: String) {
            if (synchronized(lock) { state == State.FINISHED }) return
            notifyResponse(id, message)
        }

        override fun onClosed(reason: ChainCloseReason) {
            onLog("chain connection $id closed on $dialledUrl: ${reason.describe()}")
            finish()
        }

        private fun finish() {
            val finished = markFinished() ?: return
            connections.remove(id)
            finished.socket?.destroy()
            notifyClosed(id)
        }

        /** Null when the connection had already finished. */
        private fun markFinished(): Finished? = synchronized(lock) {
            if (state == State.FINISHED) return null
            state = State.FINISHED
            pending.clear()
            Finished(socket).also { socket = null }
        }
    }

    private class Finished(val socket: ChainConnection?)

    private enum class State { CONNECTING, OPEN, FINISHED }

    private companion object {
        const val LIGHT_CLIENT = "the light client"

        // ChainProvider.connect blocks until the node answers or fails, and chainConnect is
        // called on the core's dispatcher thread, which must never block.
        val dialler: ExecutorService = Executors.newCachedThreadPool { task ->
            Thread(task, "truapi-chain-dial").apply { isDaemon = true }
        }
    }
}
