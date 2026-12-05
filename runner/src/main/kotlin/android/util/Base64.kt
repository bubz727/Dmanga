package android.util

import java.nio.charset.StandardCharsets
import java.util.Base64 as JavaBase64

/**
 * Desktop shim for Android's [Base64], backed by [java.util.Base64].
 */
object Base64 {
    const val DEFAULT: Int = 0
    const val NO_PADDING: Int = 1
    const val NO_WRAP: Int = 2
    const val CRLF: Int = 4
    const val URL_SAFE: Int = 8
    const val NO_CLOSE: Int = 16

    @JvmStatic
    fun decode(str: String, flags: Int): ByteArray =
        decode(str.toByteArray(StandardCharsets.UTF_8), flags)

    @JvmStatic
    fun decode(input: ByteArray, flags: Int): ByteArray {
        val cleaned = input.filterNot { it == '\n'.code.toByte() || it == '\r'.code.toByte() }.toByteArray()
        val decoder = if ((flags and URL_SAFE) != 0) JavaBase64.getUrlDecoder() else JavaBase64.getDecoder()
        return decoder.decode(cleaned)
    }

    @JvmStatic
    fun encode(input: ByteArray, flags: Int): ByteArray =
        encodeToString(input, flags).toByteArray(StandardCharsets.US_ASCII)

    @JvmStatic
    fun encodeToString(input: ByteArray, flags: Int): String {
        var encoder = if ((flags and URL_SAFE) != 0) JavaBase64.getUrlEncoder() else JavaBase64.getEncoder()
        if ((flags and NO_PADDING) != 0) {
            encoder = encoder.withoutPadding()
        }
        return encoder.encodeToString(input)
    }
}
