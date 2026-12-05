package android.util

/**
 * Desktop shim for Android's [Log].
 *
 * Invariant:
 * - Output MUST go to [System.err] (never [System.out], which is reserved for NDJSON RPC).
 * - Diagnostic logs from extensions (such as WebViewGlueBridge probes) are suppressed unless
 *   `-Ddmanga.debug=true` is enabled so CLI and TUI output remains clean.
 */
object Log {
    private val debugEnabled: Boolean =
        System.getProperty("dmanga.debug")?.equals("true", ignoreCase = true) == true

    @JvmStatic
    fun v(tag: String?, msg: String?): Int = log("V", tag, msg, null)

    @JvmStatic
    fun d(tag: String?, msg: String?): Int = log("D", tag, msg, null)

    @JvmStatic
    fun i(tag: String?, msg: String?): Int = log("I", tag, msg, null)

    @JvmStatic
    fun w(tag: String?, msg: String?): Int = log("W", tag, msg, null)

    @JvmStatic
    fun w(tag: String?, msg: String?, tr: Throwable?): Int = log("W", tag, msg, tr)

    @JvmStatic
    fun e(tag: String?, msg: String?): Int = log("E", tag, msg, null)

    @JvmStatic
    fun e(tag: String?, msg: String?, tr: Throwable?): Int = log("E", tag, msg, tr)

    private fun log(level: String, tag: String?, msg: String?, tr: Throwable?): Int {
        if (!debugEnabled) return 0
        System.err.println("[$level/${tag ?: "Extension"}] ${msg ?: ""}")
        tr?.printStackTrace(System.err)
        return 0
    }
}
