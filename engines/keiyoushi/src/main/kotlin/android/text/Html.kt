package android.text

import org.jsoup.Jsoup

/**
 * Minimal desktop shim for Android's [Spanned].
 */
interface Spanned : CharSequence

private class PlainSpanned(private val text: String) : Spanned, CharSequence by text {
    override fun toString(): String = text
}

/**
 * Desktop shim for Android's [Html], backed by Jsoup for HTML entity decoding and tag stripping.
 */
object Html {
    const val FROM_HTML_MODE_LEGACY: Int = 0
    const val FROM_HTML_MODE_COMPACT: Int = 63

    @JvmStatic
    fun fromHtml(source: String): Spanned = PlainSpanned(Jsoup.parse(source).text())

    @JvmStatic
    fun fromHtml(source: String, @Suppress("UNUSED_PARAMETER") flags: Int): Spanned =
        fromHtml(source)
}
