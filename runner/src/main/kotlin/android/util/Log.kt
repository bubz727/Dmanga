package android.util

/**
 * Desktop shim for Android's [Log].
 *
 * Invariant: all output MUST go to [System.err] because [System.out] is strictly
 * reserved for NDJSON JSON-RPC 2.0 frames.
 */
object Log {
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
        System.err.println("[$level/${tag ?: "Extension"}] ${msg ?: ""}")
        tr?.printStackTrace(System.err)
        return 0
    }
}
