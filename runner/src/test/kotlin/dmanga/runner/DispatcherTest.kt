package dmanga.runner

import android.app.Application
import android.content.Context
import android.net.Uri
import dmanga.runner.loader.ExtensionManager
import dmanga.runner.rpc.Dispatcher
import dmanga.runner.rpc.RpcRequest
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull

class DispatcherTest {
    private val json = Json {
        ignoreUnknownKeys = true
        encodeDefaults = true
    }

    @Test
    fun pingReturnsOkAndExtLibVersion() = runTest {
        ExtensionManager().use { manager ->
            val dispatcher = Dispatcher(manager, json)
            val resp = dispatcher.handle(RpcRequest(id = 1, method = "system.ping"))
            assertNull(resp.error)
            val result = assertNotNull(resp.result).jsonObject
            assertEquals("ok", result["status"]?.jsonPrimitive?.content)
            assertEquals("1.6", result["extLib"]?.jsonPrimitive?.content)
        }
    }

    @Test
    fun unknownMethodReturnsStructuredError() = runTest {
        ExtensionManager().use { manager ->
            val dispatcher = Dispatcher(manager, json)
            val resp = dispatcher.handle(RpcRequest(id = 2, method = "does.not.exist"))
            assertNull(resp.result)
            val err = assertNotNull(resp.error)
            assertEquals(-32601, err.code)
            assertEquals("METHOD_NOT_FOUND", err.data?.kind)
        }
    }

    @Test
    fun androidCompatUriAndPreferencesWork() {
        val uri = Uri.parse("https://api.mangadex.org/manga?limit=10&title=Solo%20Leveling")
        assertEquals("https", uri.scheme)
        assertEquals("api.mangadex.org", uri.host)
        assertEquals("10", uri.getQueryParameter("limit"))
        assertEquals("Solo Leveling", uri.getQueryParameter("title"))

        val app = Application()
        val prefs = app.getSharedPreferences("test", Context.MODE_PRIVATE)
        prefs.edit().putString("lang", "en").putBoolean("nsfw", false).apply()
        assertEquals("en", prefs.getString("lang", null))
        assertEquals(false, prefs.getBoolean("nsfw", true))
    }
}
