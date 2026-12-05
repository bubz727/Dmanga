package dmanga.runner

import android.app.Application
import dmanga.runner.loader.ExtensionManager
import dmanga.runner.rpc.Dispatcher
import dmanga.runner.rpc.RpcError
import dmanga.runner.rpc.RpcErrorData
import dmanga.runner.rpc.RpcRequest
import dmanga.runner.rpc.RpcResponse
import eu.kanade.tachiyomi.network.NetworkHelper
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import kotlinx.serialization.protobuf.ProtoBuf
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.addSingleton
import java.io.BufferedReader
import java.io.InputStreamReader
import java.io.PrintWriter
import java.nio.charset.StandardCharsets

/**
 * Entry point for the Dmanga Kotlin/JVM extension sidecar.
 *
 * Protocol invariant:
 * - `System.out` is exclusively reserved for NDJSON JSON-RPC 2.0 responses.
 * - Any extension code accidentally calling `println()` is redirected to `System.err`
 *   by capturing the original `System.out` stream for RPC output before redirecting `System.out`.
 */
fun main() {
    val rpcOut = PrintWriter(System.out, false, StandardCharsets.UTF_8)
    // Redirect System.out to System.err so third-party libraries or extensions cannot corrupt NDJSON frames.
    System.setOut(System.err)

    val rpcJson = Json {
        ignoreUnknownKeys = true
        encodeDefaults = true
        explicitNulls = true
    }

    // Mihon's Injekt Json uses `explicitNulls = false` so missing nullable fields in upstream APIs
    // deserialize as `null` instead of throwing MissingFieldException (e.g. GigaViewer PageDto.src).
    val extensionJson = Json {
        ignoreUnknownKeys = true
        explicitNulls = false
    }

    bootstrapInjekt(extensionJson)

    val extensions = ExtensionManager()
    val dispatcher = Dispatcher(extensions, rpcJson)
    val reader = BufferedReader(InputStreamReader(System.`in`, StandardCharsets.UTF_8))
    dmanga.runner.rpc.HostBridge.attach(reader, rpcOut, rpcJson)

    try {
        runBlocking {
            while (true) {
                val line = reader.readLine() ?: break
                if (line.isBlank()) continue

                val response = try {
                    val request = rpcJson.decodeFromString<RpcRequest>(line)
                    dispatcher.handle(request)
                } catch (t: Throwable) {
                    RpcResponse(
                        id = null,
                        error = RpcError(
                            code = -32700,
                            message = "Failed to parse JSON-RPC request: ${t.message}",
                            data = RpcErrorData(kind = "PARSE_ERROR", exception = t::class.java.name),
                        ),
                    )
                }

                rpcOut.println(rpcJson.encodeToString(response))
                rpcOut.flush()

                if (dispatcher.shutdownRequested) {
                    break
                }
            }
        }
    } finally {
        extensions.close()
    }
}

@OptIn(ExperimentalSerializationApi::class)
private fun bootstrapInjekt(json: Json) {
    val app = Application()
    val network = NetworkHelper(app)
    Injekt.addSingleton(app)
    Injekt.addSingleton(network)
    Injekt.addSingleton(json)
    Injekt.addSingleton<ProtoBuf>(ProtoBuf.Default)
}
