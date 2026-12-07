package android.util

import java.io.PrintWriter
import java.io.StringWriter

/**
 * Desktop shim for Android's [Log].
 *
 * Invariant:
 * - Output MUST go to [System.err] (never [System.out], which is reserved for NDJSON RPC).
 * - Diagnostic logs from extensions (such as WebViewGlueBridge probes) are suppressed unless
 *   `-Ddmanga.debug=true` is enabled so CLI and TUI output remains clean.
 */
object Log {
    const val VERBOSE: Int = 2
    const val DEBUG: Int = 3
    const val INFO: Int = 4
    const val WARN: Int = 5
    const val ERROR: Int = 6
    const val ASSERT: Int = 7

    private val debugEnabled: Boolean =
        System.getProperty("dmanga.debug")?.equals("true", ignoreCase = true) == true

    @JvmStatic
    fun v(tag: String?, msg: String?): Int = log("V", tag, msg, null)

    @JvmStatic
    fun v(tag: String?, msg: String?, tr: Throwable?): Int = log("V", tag, msg, tr)

    @JvmStatic
    fun d(tag: String?, msg: String?): Int = log("D", tag, msg, null)

    @JvmStatic
    fun d(tag: String?, msg: String?, tr: Throwable?): Int = log("D", tag, msg, tr)

    @JvmStatic
    fun i(tag: String?, msg: String?): Int = log("I", tag, msg, null)

    @JvmStatic
    fun i(tag: String?, msg: String?, tr: Throwable?): Int = log("I", tag, msg, tr)

    @JvmStatic
    fun w(tag: String?, msg: String?): Int = log("W", tag, msg, null)

    @JvmStatic
    fun w(tag: String?, msg: String?, tr: Throwable?): Int = log("W", tag, msg, tr)

    @JvmStatic
    fun w(tag: String?, tr: Throwable?): Int = log("W", tag, null, tr)

    @JvmStatic
    fun e(tag: String?, msg: String?): Int = log("E", tag, msg, null)

    @JvmStatic
    fun e(tag: String?, msg: String?, tr: Throwable?): Int = log("E", tag, msg, tr)

    @JvmStatic
    fun wtf(tag: String?, msg: String?): Int = log("A", tag, msg, null)

    @JvmStatic
    fun wtf(tag: String?, tr: Throwable?): Int = log("A", tag, null, tr)

    @JvmStatic
    fun wtf(tag: String?, msg: String?, tr: Throwable?): Int = log("A", tag, msg, tr)

    @JvmStatic
    fun println(priority: Int, tag: String?, msg: String?): Int {
        val level = when (priority) {
            VERBOSE -> "V"
            DEBUG -> "D"
            INFO -> "I"
            WARN -> "W"
            ERROR -> "E"
            ASSERT -> "A"
            else -> priority.toString()
        }
        return log(level, tag, msg, null)
    }

    @JvmStatic
    fun isLoggable(tag: String?, level: Int): Boolean = debugEnabled

    @JvmStatic
    fun getStackTraceString(tr: Throwable?): String {
        if (tr == null) return ""
        val sw = StringWriter()
        val pw = PrintWriter(sw)
        tr.printStackTrace(pw)
        pw.flush()
        return sw.toString()
    }

    private fun log(level: String, tag: String?, msg: String?, tr: Throwable?): Int {
        if (!debugEnabled) return 0
        System.err.println("[$level/${tag ?: "Extension"}] ${msg ?: ""}")
        tr?.printStackTrace(System.err)
        return 0
    }
}
