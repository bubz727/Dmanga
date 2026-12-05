package dmanga.runner.rpc

import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import java.io.BufferedReader
import java.io.PrintWriter
import java.util.concurrent.atomic.AtomicLong

/**
 * Bidirectional reverse-RPC channel allowing JVM interceptors (e.g. CloudflareInterceptor, WebView)
 * to invoke host capabilities implemented in Rust (CDP browser controller).
 *
 * Concurrency invariant:
 * - Since the sidecar processes one Rust -> JVM request at a time on the stdio transport,
 *   reverse-RPC calls synchronize on `ioLock` so outbound request and inbound response frames
 *   never interleave on stdin/stdout.
 */
object HostBridge {
    private val ioLock = Any()
    private val nextId = AtomicLong(1_000_000L)

    @Volatile
    private var reader: BufferedReader? = null

    @Volatile
    private var writer: PrintWriter? = null

    @Volatile
    private var json: Json? = null

    fun attach(reader: BufferedReader, writer: PrintWriter, json: Json) {
        synchronized(ioLock) {
            this.reader = reader
            this.writer = writer
            this.json = json
        }
    }

    fun isAttached(): Boolean = reader != null && writer != null && json != null

    /**
     * Sends a reverse JSON-RPC 2.0 request to the Rust host and blocks until the host replies.
     */
    fun callHost(method: String, params: JsonObject): JsonElement {
        synchronized(ioLock) {
            val r = reader ?: throw IllegalStateException("HostBridge is not attached")
            val w = writer ?: throw IllegalStateException("HostBridge is not attached")
            val j = json ?: throw IllegalStateException("HostBridge is not attached")

            val reqId = nextId.getAndIncrement()
            val req = RpcRequest(id = reqId, method = method, params = params)
            w.println(j.encodeToString(req))
            w.flush()

            val line = r.readLine() ?: throw IllegalStateException("Host closed stdio during reverse-RPC '$method'")
            val resp = j.decodeFromString<RpcResponse>(line)
            if (resp.error != null) {
                throw IllegalStateException("Host RPC '$method' failed: ${resp.error.message}")
            }
            return resp.result
                ?: throw IllegalStateException("Host RPC '$method' returned null result")
        }
    }
}
