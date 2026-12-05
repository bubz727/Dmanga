package android.net

import java.net.URI
import java.net.URLDecoder
import java.net.URLEncoder
import java.nio.charset.StandardCharsets

/**
 * Desktop shim for Android's [Uri], backed by [java.net.URI].
 */
class Uri private constructor(private val raw: String) {
    private val parsed: URI? = runCatching { URI(raw) }.getOrNull()

    val scheme: String? get() = parsed?.scheme
    val host: String? get() = parsed?.host
    val port: Int get() = parsed?.port ?: -1
    val authority: String? get() = parsed?.authority
    val path: String? get() = parsed?.path
    val query: String? get() = parsed?.rawQuery
    val fragment: String? get() = parsed?.fragment

    val pathSegments: List<String>
        get() = path?.split("/")?.filter { it.isNotEmpty() } ?: emptyList()

    val lastPathSegment: String?
        get() = pathSegments.lastOrNull()

    fun getQueryParameter(key: String): String? {
        val q = parsed?.rawQuery ?: return null
        return q.split("&")
            .mapNotNull { pair ->
                val idx = pair.indexOf('=')
                if (idx < 0) null
                else decode(pair.substring(0, idx)) to decode(pair.substring(idx + 1))
            }
            .firstOrNull { it.first == key }
            ?.second
    }

    fun buildUpon(): Builder {
        val builder = Builder()
        builder.scheme(scheme)
        builder.encodedAuthority(parsed?.rawAuthority)
        builder.encodedPath(parsed?.rawPath)
        parsed?.rawQuery?.split("&")?.filter { it.isNotEmpty() }?.forEach { pair ->
            val idx = pair.indexOf('=')
            if (idx >= 0) {
                builder.appendQueryParameter(decode(pair.substring(0, idx)), decode(pair.substring(idx + 1)))
            }
        }
        builder.fragment(fragment)
        return builder
    }

    override fun toString(): String = raw
    override fun equals(other: Any?): Boolean = other is Uri && raw == other.raw
    override fun hashCode(): Int = raw.hashCode()

    class Builder {
        private var scheme: String? = null
        private var authority: String? = null
        private val pathBuilder = StringBuilder()
        private val queryParams = mutableListOf<Pair<String, String>>()
        private var fragment: String? = null

        fun scheme(scheme: String?) = apply { this.scheme = scheme }
        fun authority(authority: String?) = apply { this.authority = authority }
        fun encodedAuthority(authority: String?) = apply { this.authority = authority }

        fun path(path: String?) = apply {
            pathBuilder.clear()
            if (path != null) pathBuilder.append(path)
        }

        fun encodedPath(path: String?) = path(path)

        fun appendPath(newSegment: String) = apply {
            if (pathBuilder.isEmpty() || pathBuilder.last() != '/') {
                pathBuilder.append('/')
            }
            pathBuilder.append(encode(newSegment))
        }

        fun appendEncodedPath(newSegment: String) = apply {
            if (pathBuilder.isEmpty() || pathBuilder.last() != '/') {
                pathBuilder.append('/')
            }
            pathBuilder.append(newSegment)
        }

        fun appendQueryParameter(key: String, value: String) = apply {
            queryParams.add(key to value)
        }

        fun fragment(fragment: String?) = apply { this.fragment = fragment }

        fun build(): Uri {
            val sb = StringBuilder()
            if (scheme != null) sb.append(scheme).append(':')
            if (authority != null) sb.append("//").append(authority)
            sb.append(pathBuilder)
            if (queryParams.isNotEmpty()) {
                sb.append('?')
                sb.append(queryParams.joinToString("&") { "${encode(it.first)}=${encode(it.second)}" })
            }
            if (fragment != null) sb.append('#').append(fragment)
            return Uri(sb.toString())
        }
    }

    companion object {
        @JvmStatic
        fun parse(uriString: String): Uri = Uri(uriString)

        @JvmStatic
        fun encode(s: String?): String =
            if (s == null) "" else URLEncoder.encode(s, StandardCharsets.UTF_8).replace("+", "%20")

        @JvmStatic
        fun decode(s: String?): String =
            if (s == null) "" else URLDecoder.decode(s, StandardCharsets.UTF_8)
    }
}
