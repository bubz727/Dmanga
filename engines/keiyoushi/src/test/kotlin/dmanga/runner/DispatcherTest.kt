package dmanga.runner

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Rect
import android.net.Uri
import android.text.Html
import android.util.Base64
import dmanga.runner.loader.ExtensionManager
import dmanga.runner.rpc.Dispatcher
import dmanga.runner.rpc.RpcRequest
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import eu.kanade.tachiyomi.network.CloudflareInterceptor
import okhttp3.HttpUrl.Companion.toHttpUrl
import java.io.ByteArrayOutputStream
import java.nio.file.Files
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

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
    fun androidCompatUriAndPersistentPreferencesWork() {
        val uri = Uri.parse("https://api.mangadex.org/manga?limit=10&title=Solo%20Leveling")
        assertEquals("https", uri.scheme)
        assertEquals("api.mangadex.org", uri.host)
        assertEquals("10", uri.getQueryParameter("limit"))
        assertEquals("Solo Leveling", uri.getQueryParameter("title"))

        val tempDir = Files.createTempDirectory("dmanga-prefs-test").toFile()
        try {
            val ctx1 = Context(tempDir)
            val prefs1 = ctx1.getSharedPreferences("eu.kanade.test", Context.MODE_PRIVATE)
            prefs1.edit().putString("lang", "en").putBoolean("nsfw", false).putInt("limit", 25).apply()

            // Verify persistence across a new Context instance reading from the same directory.
            val ctx2 = Context(tempDir)
            val prefs2 = ctx2.getSharedPreferences("eu.kanade.test", Context.MODE_PRIVATE)
            assertEquals("en", prefs2.getString("lang", null))
            assertEquals(false, prefs2.getBoolean("nsfw", true))
            assertEquals(25, prefs2.getInt("limit", 0))
        } finally {
            tempDir.deleteRecursively()
        }
    }

    @Test
    fun bitmapCanvasTileSwapAndPngRoundtripWork() {
        // Create a 2x1 bitmap: left pixel red, right pixel blue.
        val src = Bitmap.createBitmap(2, 1, Bitmap.Config.ARGB_8888)
        val red = 0xFFFF0000.toInt()
        val blue = 0xFF0000FF.toInt()
        src.setPixel(0, 0, red)
        src.setPixel(1, 0, blue)

        // Swap the two 1x1 tiles onto a destination bitmap using Canvas.drawBitmap.
        val dst = Bitmap.createBitmap(2, 1, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(dst)
        canvas.drawBitmap(src, Rect(0, 0, 1, 1), Rect(1, 0, 2, 1), null)
        canvas.drawBitmap(src, Rect(1, 0, 2, 1), Rect(0, 0, 1, 1), null)

        assertEquals(blue, dst.getPixel(0, 0))
        assertEquals(red, dst.getPixel(1, 0))

        val out = ByteArrayOutputStream()
        assertTrue(dst.compress(Bitmap.CompressFormat.PNG, 100, out))
        val decoded = assertNotNull(BitmapFactory.decodeByteArray(out.toByteArray(), 0, out.size()))
        assertEquals(2, decoded.width)
        assertEquals(1, decoded.height)
        assertEquals(blue, decoded.getPixel(0, 0))
        assertEquals(red, decoded.getPixel(1, 0))
    }

    @Test
    fun base64AndHtmlShimsWork() {
        val encoded = Base64.encodeToString("hello+world/test".toByteArray(), Base64.URL_SAFE or Base64.NO_PADDING)
        val decoded = String(Base64.decode(encoded, Base64.URL_SAFE))
        assertEquals("hello+world/test", decoded)

        val plain = Html.fromHtml("<b>Solo &amp; Leveling</b><br/>Ch. 1", Html.FROM_HTML_MODE_LEGACY).toString()
        assertEquals("Solo & Leveling Ch. 1", plain)
    }

    @Test
    fun wafChallengeJsonResolvesAgainstOrigin() {
        val apiUrl = "https://comix.to/api/v2/manga?page=1".toHttpUrl()
        val resolved = CloudflareInterceptor.parseWafChallengeUrl(
            apiUrl,
            """{"error":"captcha_required","challenge":"/@waf/challenge"}""",
        )
        assertEquals("https://comix.to/@waf/challenge", resolved?.toString())
        assertEquals(null, CloudflareInterceptor.parseWafChallengeUrl(apiUrl, """{"error":"forbidden"}"""))
        assertEquals(null, CloudflareInterceptor.parseWafChallengeUrl(apiUrl, "<html>blocked</html>"))
    }
}
