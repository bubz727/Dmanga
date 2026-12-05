package eu.kanade.tachiyomi.network

import android.content.Context
import okhttp3.Interceptor
import okhttp3.OkHttpClient
import okhttp3.Response
import java.io.IOException
import java.util.concurrent.TimeUnit

/**
 * Standardized HTTP error exception expected by extensionLib 1.6.
 */
class HttpException(val code: Int) : IllegalStateException("HTTP error $code")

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
 * Placeholder Cloudflare interceptor required by Keiyoushi's `KeiSource` client builder.
 * Will be wired to Rust's CDP `host.solveCloudflare` reverse-RPC in Phase 2.
 */
class CloudflareInterceptor : Interceptor {
    override fun intercept(chain: Interceptor.Chain): Response = chain.proceed(chain.request())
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
    val client: OkHttpClient = OkHttpClient.Builder()
        .connectTimeout(30, TimeUnit.SECONDS)
        .readTimeout(30, TimeUnit.SECONDS)
        .callTimeout(2, TimeUnit.MINUTES)
        .addInterceptor(UncaughtExceptionInterceptor())
        .addInterceptor(UserAgentInterceptor(DEFAULT_USER_AGENT))
        .addInterceptor(CloudflareInterceptor())
        .build()

    companion object {
        private const val DEFAULT_USER_AGENT =
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
    }
}
