package eu.kanade.tachiyomi.network

import android.content.Context
import dmanga.runner.rpc.HostBridge
import kotlinx.serialization.json.Json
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
 * Desktop implementation of extensionLib's [JavaScriptEngine], delegating execution to
 * Chromium's V8 runtime over the Rust CDP bridge (`host.webviewOpen` -> `host.webviewEval`).
 */
class JavaScriptEngine(@Suppress("UNUSED_PARAMETER") context: Context) {
    @Suppress("UNCHECKED_CAST", "RedundantSuspendModifier")
    suspend fun <T> evaluate(script: String): T {
        if (!HostBridge.isAttached()) {
            throw IllegalStateException("JavaScriptEngine requires an active CDP HostBridge")
        }

        val openResp = HostBridge.callHost(
            "host.webviewOpen",
            JsonObject(mapOf("url" to JsonPrimitive("about:blank"))),
        ).jsonObject
        val sessionId = openResp["sessionId"]?.jsonPrimitive?.contentOrNull
            ?: throw IllegalStateException("Failed to open CDP session for JavaScriptEngine")

        try {
            val evalResp = HostBridge.callHost(
                "host.webviewEval",
                JsonObject(
                    mapOf(
                        "sessionId" to JsonPrimitive(sessionId),
                        "script" to JsonPrimitive(script),
                        "waitMs" to JsonPrimitive(200),
                    ),
                ),
            ).jsonObject
            val raw = evalResp["scriptResult"]?.jsonPrimitive?.contentOrNull
                ?: return null as T
            val parsed = runCatching { Json.parseToJsonElement(raw).jsonPrimitive }.getOrNull()
                ?: return raw as T
            val value: Any? = when {
                parsed.isString -> parsed.content
                parsed.booleanOrNull != null -> parsed.booleanOrNull
                parsed.intOrNull != null -> parsed.intOrNull
                parsed.longOrNull != null -> parsed.longOrNull
                parsed.doubleOrNull != null -> parsed.doubleOrNull
                else -> parsed.contentOrNull
            }
            return value as T
        } finally {
            runCatching {
                HostBridge.callHost(
                    "host.webviewClose",
                    JsonObject(mapOf("sessionId" to JsonPrimitive(sessionId))),
                )
            }
        }
    }
}
