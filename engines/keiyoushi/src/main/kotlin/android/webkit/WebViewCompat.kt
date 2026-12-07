package android.webkit

import android.content.Context
import android.net.Uri
import android.view.View
import dmanga.runner.rpc.HostBridge
import eu.kanade.tachiyomi.network.NetworkHelper
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.Cookie
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.get
import java.io.InputStream

/**
 * Desktop shim for Android's [JavascriptInterface] annotation.
 */
@Target(AnnotationTarget.FUNCTION)
@Retention(AnnotationRetention.RUNTIME)
annotation class JavascriptInterface

/**
 * Desktop shim for Android's [ConsoleMessage].
 */
class ConsoleMessage(
    private val message: String,
    private val sourceId: String,
    private val lineNumber: Int,
    private val messageLevel: MessageLevel,
) {
    fun message(): String = message
    fun sourceId(): String = sourceId
    fun lineNumber(): Int = lineNumber
    fun messageLevel(): MessageLevel = messageLevel

    enum class MessageLevel {
        TIP,
        LOG,
        WARNING,
        ERROR,
        DEBUG,
    }
}

/**
 * Desktop shim for Android's [WebResourceError].
 */
abstract class WebResourceError {
    abstract fun getErrorCode(): Int
    abstract fun getDescription(): CharSequence
}

/**
 * Desktop shim for Android's [RenderProcessGoneDetail].
 */
abstract class RenderProcessGoneDetail {
    abstract fun didCrash(): Boolean
    abstract fun rendererPriorityAtExit(): Int
}

/**
 * Desktop shim for Android's [WebChromeClient].
 */
open class WebChromeClient {
    open fun onConsoleMessage(consoleMessage: ConsoleMessage?): Boolean = false
}

/**
 * Desktop shim for Android's [ValueCallback].
 */
fun interface ValueCallback<T> {
    fun onReceiveValue(value: T)
}

/**
 * Desktop shim for Android's [WebSettings].
 */
class WebSettings {
    var javaScriptEnabled: Boolean = true
    var domStorageEnabled: Boolean = true
    var databaseEnabled: Boolean = true
    var blockNetworkImage: Boolean = false
    var useWideViewPort: Boolean = false
    var loadWithOverviewMode: Boolean = false
    var mixedContentMode: Int = 0
    var userAgentString: String =
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
}

/**
 * Desktop shim for Android's [WebResourceRequest].
 */
interface WebResourceRequest {
    fun getUrl(): Uri
    fun isForMainFrame(): Boolean
    fun getMethod(): String
    fun getRequestHeaders(): Map<String, String>
}

private class SimpleWebResourceRequest(
    private val rawUrl: String,
    private val mainFrame: Boolean = false,
    private val headers: Map<String, String> = emptyMap(),
) : WebResourceRequest {
    override fun getUrl(): Uri = Uri.parse(rawUrl)
    override fun isForMainFrame(): Boolean = mainFrame
    override fun getMethod(): String = "GET"
    override fun getRequestHeaders(): Map<String, String> = headers
}

/**
 * Desktop shim for Android's [WebResourceResponse].
 */
open class WebResourceResponse(
    val mimeType: String?,
    val encoding: String?,
    val data: InputStream?,
)

/**
 * Desktop shim for Android's [WebViewClient].
 */
open class WebViewClient {
    open fun onPageStarted(view: WebView?, url: String?, favicon: android.graphics.Bitmap?) {}

    open fun onPageFinished(view: WebView?, url: String?) {}

    open fun onReceivedError(view: WebView?, request: WebResourceRequest?, error: WebResourceError?) {}

    open fun onRenderProcessGone(view: WebView?, detail: RenderProcessGoneDetail?): Boolean = false

    open fun shouldInterceptRequest(view: WebView?, request: WebResourceRequest?): WebResourceResponse? = null

    @Deprecated("Deprecated in Android API")
    open fun shouldInterceptRequest(view: WebView?, url: String?): WebResourceResponse? = null
}

/**
 * Desktop shim for Android's [WebView], bridged to Rust's Chromium CDP controller
 * via reverse-RPC `host.webviewLoad`.
 *
 * Supports:
 * - `loadUrl(url, headers)` with `WebViewClient.shouldInterceptRequest` & `onPageFinished` callbacks
 * - `evaluateJavascript(script, callback)` for custom JS script injection and evaluation
 */
open class WebView(context: Context) : View(context) {
    val settings: WebSettings = WebSettings()
    var webViewClient: WebViewClient = WebViewClient()
    var webChromeClient: WebChromeClient? = null

    private var currentUrl: String? = null
    private var lastHeaders: Map<String, String> = emptyMap()
    private var cdpSessionId: String? = null
    private val jsInterfaces = LinkedHashMap<String, Any>()

    fun addJavascriptInterface(obj: Any, name: String) {
        jsInterfaces[name] = obj
    }

    fun removeJavascriptInterface(name: String) {
        jsInterfaces.remove(name)
    }

    fun clearCache(@Suppress("UNUSED_PARAMETER") includeDiskFiles: Boolean) {}

    fun clearHistory() {}

    fun loadDataWithBaseURL(
        baseUrl: String?,
        data: String,
        @Suppress("UNUSED_PARAMETER") mimeType: String?,
        @Suppress("UNUSED_PARAMETER") encoding: String?,
        @Suppress("UNUSED_PARAMETER") historyUrl: String?,
    ) {
        val targetUrl = baseUrl ?: "about:blank"
        executeCdpLoad(targetUrl, emptyMap(), data)
    }

    fun loadUrl(url: String) {
        loadUrl(url, emptyMap())
    }

    fun loadUrl(url: String, additionalHttpHeaders: Map<String, String>) {
        executeCdpLoad(url, additionalHttpHeaders, null)
    }

    private fun executeCdpLoad(
        url: String,
        additionalHttpHeaders: Map<String, String>,
        htmlData: String?,
    ) {
        closeCdpSession()
        currentUrl = url
        lastHeaders = additionalHttpHeaders

        if (!HostBridge.isAttached()) {
            webViewClient.onPageFinished(this, url)
            return
        }

        val headersJson = JsonObject(
            additionalHttpHeaders.mapValues { JsonPrimitive(it.value) },
        )
        val jsIfacesJson = buildJsInterfacesParam()
        val params = LinkedHashMap<String, JsonElement>()
        params["url"] = JsonPrimitive(url)
        params["headers"] = headersJson
        if (htmlData != null) {
            params["htmlData"] = JsonPrimitive(htmlData)
        }
        if (jsIfacesJson.isNotEmpty()) {
            params["jsInterfaces"] = JsonObject(jsIfacesJson)
        }

        val result = HostBridge.callHost("host.webviewOpen", JsonObject(params)).jsonObject
        cdpSessionId = result["sessionId"]?.jsonPrimitive?.contentOrNull

        syncCookies(url, result)
        webViewClient.onPageStarted(this, url, null)
        dispatchJsBridgeCalls(result)

        val intercepted = result["interceptedUrls"]?.jsonArray.orEmpty()
        for (elem in intercepted) {
            val reqUrl = elem.jsonPrimitive.contentOrNull ?: continue
            val req = SimpleWebResourceRequest(reqUrl, mainFrame = reqUrl == url, headers = additionalHttpHeaders)
            webViewClient.shouldInterceptRequest(this, req)
        }

        webViewClient.onPageFinished(this, url)
    }

    private fun buildJsInterfacesParam(): Map<String, JsonElement> {
        val out = LinkedHashMap<String, JsonElement>()
        for ((ifaceName, obj) in jsInterfaces) {
            val methods = obj.javaClass.methods
                .filter { it.isAnnotationPresent(JavascriptInterface::class.java) }
                .map { it.name }
                .distinct()
            if (methods.isNotEmpty()) {
                out[ifaceName] = JsonArray(methods.map { JsonPrimitive(it) })
            }
        }
        return out
    }

    private fun dispatchJsBridgeCalls(result: JsonObject) {
        val calls = result["jsCalls"]?.jsonArray ?: return
        for (elem in calls) {
            val obj = elem.jsonObject
            val iface = obj["iface"]?.jsonPrimitive?.contentOrNull ?: continue
            val methodName = obj["method"]?.jsonPrimitive?.contentOrNull ?: continue
            val args = obj["args"]?.jsonArray
                ?.map { it.jsonPrimitive.contentOrNull ?: "" }
                .orEmpty()
            val target = jsInterfaces[iface] ?: continue
            val method = target.javaClass.methods.firstOrNull { m ->
                m.name == methodName &&
                    m.isAnnotationPresent(JavascriptInterface::class.java) &&
                    m.parameterCount == args.size
            } ?: continue
            runCatching {
                method.isAccessible = true
                method.invoke(target, *args.toTypedArray())
            }
        }
    }

    fun evaluateJavascript(script: String, resultCallback: ValueCallback<String>?) {
        val sid = cdpSessionId
        if (sid == null || !HostBridge.isAttached()) {
            resultCallback?.onReceiveValue("null")
            return
        }

        val jsIfacesJson = buildJsInterfacesParam()
        val params = LinkedHashMap<String, JsonElement>()
        params["sessionId"] = JsonPrimitive(sid)
        params["script"] = JsonPrimitive(script)
        params["waitMs"] = JsonPrimitive(1_500)
        if (jsIfacesJson.isNotEmpty()) {
            params["jsInterfaces"] = JsonObject(jsIfacesJson)
        }

        val result = HostBridge.callHost(
            "host.webviewEval",
            JsonObject(params),
        ).jsonObject

        dispatchJsBridgeCalls(result)
        val scriptResult = result["scriptResult"]?.jsonPrimitive?.contentOrNull ?: "null"
        resultCallback?.onReceiveValue(scriptResult)
    }

    fun stopLoading() {}

    fun destroy() {
        closeCdpSession()
        currentUrl = null
        lastHeaders = emptyMap()
    }

    private fun closeCdpSession() {
        val sid = cdpSessionId ?: return
        cdpSessionId = null
        if (HostBridge.isAttached()) {
            runCatching {
                HostBridge.callHost(
                    "host.webviewClose",
                    JsonObject(mapOf("sessionId" to JsonPrimitive(sid))),
                )
            }
        }
    }

    private fun syncCookies(url: String, result: JsonObject) {
        val httpUrl = url.toHttpUrlOrNull() ?: return
        val parsed = result["cookies"]?.jsonArray?.mapNotNull { elem ->
            val obj = elem.jsonObject
            val name = obj["name"]?.jsonPrimitive?.contentOrNull ?: return@mapNotNull null
            val value = obj["value"]?.jsonPrimitive?.contentOrNull ?: return@mapNotNull null
            val domain = (obj["domain"]?.jsonPrimitive?.contentOrNull ?: httpUrl.host).trimStart('.')
            val path = obj["path"]?.jsonPrimitive?.contentOrNull ?: "/"
            runCatching {
                Cookie.Builder()
                    .name(name)
                    .value(value)
                    .domain(domain)
                    .path(path)
                    .build()
            }.getOrNull()
        }.orEmpty()

        if (parsed.isNotEmpty()) {
            runCatching {
                Injekt.get<NetworkHelper>().cookieJar.putRawCookies(httpUrl, parsed)
            }
        }
    }
}

/**
 * Desktop shim for Android's [CookieManager], backed by [NetworkHelper.cookieJar].
 */
class CookieManager private constructor() {
    fun getCookie(url: String): String? {
        val httpUrl = url.toHttpUrlOrNull() ?: return null
        val cookies = runCatching {
            Injekt.get<NetworkHelper>().cookieJar.loadForRequest(httpUrl)
        }.getOrDefault(emptyList())
        return if (cookies.isEmpty()) null else cookies.joinToString("; ") { "${it.name}=${it.value}" }
    }

    fun setCookie(url: String, value: String) {
        val httpUrl = url.toHttpUrlOrNull() ?: return
        val cookie = Cookie.parse(httpUrl, value) ?: return
        runCatching {
            Injekt.get<NetworkHelper>().cookieJar.putRawCookies(httpUrl, listOf(cookie))
        }
    }

    fun removeAllCookies(callback: ValueCallback<Boolean>?) {
        callback?.onReceiveValue(true)
    }

    companion object {
        private val instance = CookieManager()

        @JvmStatic
        fun getInstance(): CookieManager = instance
    }
}
