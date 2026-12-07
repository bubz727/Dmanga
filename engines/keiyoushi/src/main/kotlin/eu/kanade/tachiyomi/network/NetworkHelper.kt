package eu.kanade.tachiyomi.network

import android.content.Context
import dmanga.runner.rpc.HostBridge
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.Cookie
import okhttp3.CookieJar
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.Interceptor
import okhttp3.OkHttpClient
import okhttp3.Response
import java.io.File
import java.io.IOException
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit

/**
 * Standardized HTTP error exception expected by extensionLib 1.6.
 */
class HttpException(val code: Int) : IllegalStateException(formatHttpError(code)) {
    companion object {
        private fun formatHttpError(code: Int): String = when (code) {
            401 -> "HTTP 401: authentication required or session expired (try 'dmanga auth <site>')"
            403 -> "HTTP 403: access forbidden or session expired (try 'dmanga auth <site>')"
            404 -> "HTTP 404: resource not found"
            429 -> "HTTP 429: rate limited by upstream server"
            500, 502, 503, 504 -> "HTTP $code: upstream server error"
            else -> "HTTP error $code"
        }
    }
}

/**
 * Retries HTTP 429 (Too Many Requests) responses in OkHttp using the server's `Retry-After`
 * header (capped at 15 seconds) or short exponential backoff, up to 2 retries.
 */
class RateLimitRetryInterceptor : Interceptor {
    override fun intercept(chain: Interceptor.Chain): Response {
        val request = chain.request()
        var response = chain.proceed(request)
        var attempt = 0
        while (response.code == 429 && attempt < MAX_RETRIES) {
            val retryAfterSecs = response.header("Retry-After")?.trim()?.toLongOrNull()
            val delayMs = if (retryAfterSecs != null && retryAfterSecs > 0) {
                (retryAfterSecs.coerceAtMost(15L)) * 1_000L
            } else {
                1_000L * (1L shl attempt)
            }
            response.close()
            try {
                Thread.sleep(delayMs)
            } catch (_: InterruptedException) {
                Thread.currentThread().interrupt()
                break
            }
            attempt++
            response = chain.proceed(request)
        }
        return response
    }

    companion object {
        private const val MAX_RETRIES = 2
    }
}

/**
 * Converts uncaught exceptions thrown by downstream OkHttp interceptors into [IOException].
 */
class UncaughtExceptionInterceptor : Interceptor {
    override fun intercept(chain: Interceptor.Chain): Response {
        return try {
            chain.proceed(chain.request())
        } catch (e: Exception) {
            if (e is IOException) {
                throw e
            } else {
                throw IOException(e)
            }
        }
    }
}

/**
 * Ensures every outbound request carries a desktop User-Agent header when none is explicitly set.
 */
class UserAgentInterceptor(private val defaultUserAgent: String) : Interceptor {
    override fun intercept(chain: Interceptor.Chain): Response {
        val original = chain.request()
        return if (original.header("User-Agent").isNullOrBlank()) {
            val updated = original.newBuilder()
                .header("User-Agent", defaultUserAgent)
                .build()
            chain.proceed(updated)
        } else {
            chain.proceed(original)
        }
    }
}

/**
 * Thread-safe in-memory [CookieJar] shared across OkHttp requests and populated by [CloudflareInterceptor].
 */
class MemoryCookieJar : CookieJar {
    private val store = ConcurrentHashMap<String, MutableList<Cookie>>()

    override fun saveFromResponse(url: HttpUrl, cookies: List<Cookie>) {
        if (cookies.isEmpty()) return
        val host = url.host.lowercase()
        val list = store.computeIfAbsent(host) { mutableListOf() }
        synchronized(list) {
            for (cookie in cookies) {
                list.removeAll { it.name == cookie.name && it.domain == cookie.domain && it.path == cookie.path }
                list.add(cookie)
            }
        }
    }

    override fun loadForRequest(url: HttpUrl): List<Cookie> {
        val now = System.currentTimeMillis()
        val host = url.host.lowercase()
        val result = mutableListOf<Cookie>()
        for ((domain, list) in store) {
            if (host == domain || host.endsWith(".$domain")) {
                synchronized(list) {
                    list.removeAll { it.expiresAt < now }
                    result.addAll(list.filter { it.matches(url) })
                }
            }
        }
        return result
    }

    fun putRawCookies(url: HttpUrl, cookies: List<Cookie>) {
        saveFromResponse(url, cookies)
    }

    fun putDomainCookies(domain: String, cookies: List<Cookie>) {
        if (cookies.isEmpty()) return
        val key = domain.trimStart('.').lowercase()
        val list = store.computeIfAbsent(key) { mutableListOf() }
        synchronized(list) {
            for (cookie in cookies) {
                list.removeAll { it.name == cookie.name && it.domain == cookie.domain && it.path == cookie.path }
                list.add(cookie)
            }
        }
    }
}

/**
 * Detects Cloudflare HTTP 403/503 challenges and delegates solving to the Rust CDP controller
 * via reverse-RPC (`host.solveCloudflare`), then replays the request with fresh clearance cookies
 * and persists the solved User-Agent per domain so subsequent requests match `cf_clearance`.
 */
class CloudflareInterceptor(private val cookieJar: MemoryCookieJar) : Interceptor {
    private val solvedUserAgents = ConcurrentHashMap<String, String>()

    fun registerUserAgent(domain: String, userAgent: String) {
        val cleanDomain = domain.trimStart('.').lowercase()
        if (cleanDomain.isNotBlank() && userAgent.isNotBlank()) {
            solvedUserAgents[cleanDomain] = userAgent
        }
    }

    override fun intercept(chain: Interceptor.Chain): Response {
        val originalRequest = chain.request()
        val initialRequest = findSolvedUserAgent(originalRequest.url.host)?.let { ua ->
            originalRequest.newBuilder().header("User-Agent", ua).build()
        } ?: originalRequest

        val response = chain.proceed(initialRequest)

        val wafChallengeUrl = extractWafChallengeUrl(response)
        if (wafChallengeUrl == null && !isCloudflareChallenge(response)) {
            return response
        }

        if (!HostBridge.isAttached()) {
            return response
        }

        response.close()
        val url = initialRequest.url
        val solveUrl = wafChallengeUrl ?: url
        val ua = initialRequest.header("User-Agent") ?: ""
        val rpcParams = buildMap<String, JsonElement> {
            put("url", JsonPrimitive(solveUrl.toString()))
            put("userAgent", JsonPrimitive(ua))
            if (wafChallengeUrl != null) {
                put("customChallenge", JsonPrimitive(true))
            }
        }
        val solved = HostBridge.callHost(
            "host.solveCloudflare",
            JsonObject(rpcParams),
        ).jsonObject

        val solvedUa = solved["userAgent"]?.jsonPrimitive?.contentOrNull
            ?.takeIf { it.isNotBlank() && it != "null" } ?: ua
        val parsedCookies = solved["cookies"]?.jsonArray?.mapNotNull { elem ->
            val obj = elem.jsonObject
            val name = obj["name"]?.jsonPrimitive?.contentOrNull ?: return@mapNotNull null
            val value = obj["value"]?.jsonPrimitive?.contentOrNull ?: return@mapNotNull null
            val domain = (obj["domain"]?.jsonPrimitive?.contentOrNull ?: url.host).trimStart('.')
            val path = obj["path"]?.jsonPrimitive?.contentOrNull ?: "/"
            val secure = obj["secure"]?.jsonPrimitive?.booleanOrNull ?: false
            val httpOnly = obj["httpOnly"]?.jsonPrimitive?.booleanOrNull ?: false
            runCatching {
                Cookie.Builder()
                    .name(name)
                    .value(value)
                    .domain(domain)
                    .path(path)
                    .apply {
                        if (secure) secure()
                        if (httpOnly) httpOnly()
                    }
                    .build()
            }.getOrNull()
        }.orEmpty()

        for (cookie in parsedCookies) {
            cookieJar.putDomainCookies(cookie.domain, listOf(cookie))
        }
        if (solvedUa.isNotBlank()) {
            solvedUserAgents[url.host.lowercase()] = solvedUa
            for (cookie in parsedCookies) {
                solvedUserAgents[cookie.domain.lowercase()] = solvedUa
            }
        }

        val retryBuilder = initialRequest.newBuilder()
        if (solvedUa.isNotBlank()) {
            retryBuilder.header("User-Agent", solvedUa)
        }
        return chain.proceed(retryBuilder.build())
    }

    private fun findSolvedUserAgent(host: String): String? {
        val lower = host.lowercase()
        solvedUserAgents[lower]?.let { return it }
        for ((domain, ua) in solvedUserAgents) {
            if (lower.endsWith(".$domain")) {
                return ua
            }
        }
        return null
    }

    private fun isCloudflareChallenge(response: Response): Boolean {
        if (response.code != 403 && response.code != 503) return false
        val server = response.header("Server").orEmpty().lowercase()
        val mitigated = response.header("cf-mitigated").orEmpty().lowercase()
        return mitigated.contains("challenge") || server.contains("cloudflare")
    }

    /**
     * Detects JSON WAF challenge responses (e.g. `{"error":"captcha_required","challenge":"/@waf/challenge"}`)
     * returned by API endpoints behind Turnstile/custom WAF gateways and resolves the challenge path
     * against the request origin so the CDP browser opens the interactive challenge page instead of raw JSON.
     */
    internal fun extractWafChallengeUrl(response: Response): HttpUrl? {
        if (response.code != 403 && response.code != 503) return null
        val contentType = response.header("Content-Type").orEmpty().lowercase()
        if (!contentType.contains("json")) return null
        val body = runCatching { response.peekBody(4096).string() }.getOrNull()?.trim() ?: return null
        return parseWafChallengeUrl(response.request.url, body)
    }

    companion object {
        internal fun parseWafChallengeUrl(requestUrl: HttpUrl, jsonBody: String): HttpUrl? {
            if (!jsonBody.startsWith("{")) return null
            val obj = runCatching { Json.parseToJsonElement(jsonBody).jsonObject }.getOrNull() ?: return null
            val challengePath = obj["challenge"]?.jsonPrimitive?.contentOrNull?.trim()
                ?.takeIf { it.isNotEmpty() } ?: return null
            return requestUrl.resolve(challengePath)
        }
    }
}

/**
 * Desktop network helper injected into Keiyoushi extensions via Injekt.
 *
 * Invariant (verified against Keiyoushi extensionLib 1.6 bytecode):
 * - `UncaughtExceptionInterceptor`, `UserAgentInterceptor`, and `CloudflareInterceptor`
 *   MUST be present in `client.interceptors`.
 * - `BrotliInterceptor` and `IgnoreGzipInterceptor` MUST NOT be present in the default client
 *   because `KeiSource` attaches its own compression interceptor.
 */
class NetworkHelper(@Suppress("UNUSED_PARAMETER") context: Context) {
    val cookieJar: MemoryCookieJar = MemoryCookieJar()
    private val cloudflareInterceptor: CloudflareInterceptor = CloudflareInterceptor(cookieJar)

    val client: OkHttpClient = OkHttpClient.Builder()
        .cookieJar(cookieJar)
        .connectTimeout(30, TimeUnit.SECONDS)
        .readTimeout(30, TimeUnit.SECONDS)
        .callTimeout(2, TimeUnit.MINUTES)
        .addInterceptor(UncaughtExceptionInterceptor())
        .addInterceptor(UserAgentInterceptor(DEFAULT_USER_AGENT))
        .addInterceptor(RateLimitRetryInterceptor())
        .addInterceptor(cloudflareInterceptor)
        .build()

    init {
        loadPersistedCookies(System.getProperty("dmanga.cookies.file"))
    }

    /**
     * Pre-loads persisted session cookies and User-Agents saved by Rust (`cookies.json`,
     * populated via `dmanga auth` or Cloudflare verification) into OkHttp's [MemoryCookieJar]
     * so authenticated/paid chapters and protected sources work from the very first request.
     */
    internal fun loadPersistedCookies(cookiesFilePath: String?) {
        if (cookiesFilePath.isNullOrBlank()) return
        val file = File(cookiesFilePath)
        if (!file.isFile) return

        runCatching {
            val root = Json.parseToJsonElement(file.readText()).jsonObject
            val domains = root["domains"]?.jsonObject ?: return
            for ((host, sessionElem) in domains) {
                val session = sessionElem.jsonObject
                val ua = session["userAgent"]?.jsonPrimitive?.contentOrNull
                    ?.takeIf { it.isNotBlank() && it != "null" }
                    .orEmpty()
                if (ua.isNotBlank()) {
                    cloudflareInterceptor.registerUserAgent(host, ua)
                }

                val parsed = session["cookies"]?.jsonArray?.mapNotNull { elem ->
                    val obj = elem.jsonObject
                    val name = obj["name"]?.jsonPrimitive?.contentOrNull ?: return@mapNotNull null
                    val value = obj["value"]?.jsonPrimitive?.contentOrNull ?: return@mapNotNull null
                    val domain = (obj["domain"]?.jsonPrimitive?.contentOrNull ?: host).trimStart('.')
                    val path = obj["path"]?.jsonPrimitive?.contentOrNull ?: "/"
                    val secure = obj["secure"]?.jsonPrimitive?.booleanOrNull ?: false
                    val httpOnly = obj["httpOnly"]?.jsonPrimitive?.booleanOrNull ?: false
                    runCatching {
                        Cookie.Builder()
                            .name(name)
                            .value(value)
                            .domain(domain)
                            .path(path)
                            .apply {
                                if (secure) secure()
                                if (httpOnly) httpOnly()
                            }
                            .build()
                    }.getOrNull()
                }.orEmpty()

                if (parsed.isNotEmpty()) {
                    val baseUrl = "https://${host.trimStart('.')}/".toHttpUrlOrNull()
                    if (baseUrl != null) {
                        cookieJar.putRawCookies(baseUrl, parsed)
                    } else {
                        cookieJar.putDomainCookies(host, parsed)
                    }
                    for (cookie in parsed) {
                        cookieJar.putDomainCookies(cookie.domain, listOf(cookie))
                        if (ua.isNotBlank()) {
                            cloudflareInterceptor.registerUserAgent(cookie.domain, ua)
                        }
                    }
                }
            }
        }
    }

    companion object {
        private const val DEFAULT_USER_AGENT =
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
    }
}
