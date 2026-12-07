package app.cash.quickjs

import android.util.Log
import dmanga.runner.rpc.HostBridge
import java.io.Closeable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull

/**
 * Desktop shim for `app.cash.quickjs.QuickJs`.
 *
 * Keeps a single persistent Chromium V8 session open over [HostBridge] (`host.webviewOpen` ->
 * `host.webviewEval` -> `host.webviewClose`) so variables and helper functions defined in earlier
 * [evaluate] calls remain in scope for subsequent calls on the same [QuickJs] instance.
 */
class QuickJs private constructor() : Closeable {
    private var sessionId: String? = null
    private var closed: Boolean = false

    private fun ensureSession(): String {
        check(!closed) { "QuickJs instance is already closed" }
        sessionId?.let { return it }
        if (!HostBridge.isAttached()) {
            throw QuickJsException("QuickJs requires an active CDP HostBridge")
        }
        val openResp = HostBridge.callHost(
            "host.webviewOpen",
            JsonObject(mapOf("url" to JsonPrimitive("about:blank"))),
        ).jsonObject
        val id = openResp["sessionId"]?.jsonPrimitive?.contentOrNull
            ?: throw QuickJsException("Failed to open CDP session for QuickJs")
        sessionId = id
        return id
    }

    fun evaluate(script: String): Any? = evaluate(script, "?")

    fun evaluate(script: String, @Suppress("UNUSED_PARAMETER") fileName: String): Any? {
        val id = ensureSession()
        val evalResp = try {
            HostBridge.callHost(
                "host.webviewEval",
                JsonObject(
                    mapOf(
                        "sessionId" to JsonPrimitive(id),
                        "script" to JsonPrimitive(script),
                        "waitMs" to JsonPrimitive(200),
                    ),
                ),
            ).jsonObject
        } catch (t: Throwable) {
            throw QuickJsException(t.message ?: "QuickJs evaluation failed")
        }

        val scriptError = evalResp["scriptError"]?.jsonPrimitive?.contentOrNull
        if (scriptError != null) {
            Log.d("QuickJs", "eval(len=${script.length}) threw: $scriptError | head=${script.take(200)}")
            throw QuickJsException(scriptError)
        }
        val raw = evalResp["scriptResult"]?.jsonPrimitive?.contentOrNull
        Log.d("QuickJs", "eval(len=${script.length}) -> ${raw?.take(120)}")
        if (raw == null) return null
        val element = runCatching { Json.parseToJsonElement(raw) }.getOrNull() ?: return raw
        return decodeElement(element)
    }

    private fun decodeElement(element: JsonElement): Any? = when (element) {
        is JsonNull -> null
        is JsonPrimitive -> when {
            element.isString -> element.content
            element.booleanOrNull != null -> element.booleanOrNull
            element.intOrNull != null -> element.intOrNull
            element.longOrNull != null -> element.longOrNull
            element.doubleOrNull != null -> element.doubleOrNull
            else -> element.contentOrNull
        }
        is JsonArray -> element.map(::decodeElement).toTypedArray()
        is JsonObject -> element.mapValues { (_, v) -> decodeElement(v) }
    }

    override fun close() {
        if (closed) return
        closed = true
        val id = sessionId ?: return
        sessionId = null
        runCatching {
            HostBridge.callHost(
                "host.webviewClose",
                JsonObject(mapOf("sessionId" to JsonPrimitive(id))),
            )
        }
    }

    companion object {
        @JvmStatic
        fun create(): QuickJs = QuickJs()
    }
}
