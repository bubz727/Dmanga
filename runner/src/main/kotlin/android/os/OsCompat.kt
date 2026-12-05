package android.os

import java.util.Locale

/**
 * Minimal shim for Android's [Build] and [Build.VERSION].
 * Fields are annotated with [@JvmField] or `const` to match Android's Java static field ABI.
 */
object Build {
    const val MANUFACTURER: String = "Google"
    const val MODEL: String = "Pixel 8"
    const val BRAND: String = "google"
    const val DEVICE: String = "shiba"

    object VERSION {
        const val SDK_INT: Int = 34
        const val RELEASE: String = "14"
        const val CODENAME: String = "REL"
    }
}

/**
 * Minimal shim for Android's [Bundle].
 */
class Bundle

/**
 * Minimal shim for Android's [LocaleList].
 */
class LocaleList(private vararg val locales: Locale) {
    fun size(): Int = locales.size
    fun get(index: Int): Locale = locales[index]
    fun isEmpty(): Boolean = locales.isEmpty()

    companion object {
        @JvmStatic
        fun getDefault(): LocaleList = LocaleList(Locale.getDefault())
    }
}

/**
 * Minimal shim for Android's [SystemClock].
 */
object SystemClock {
    @JvmStatic
    fun elapsedRealtime(): Long = System.nanoTime() / 1_000_000L

    @JvmStatic
    fun uptimeMillis(): Long = System.currentTimeMillis()
}

/**
 * Minimal desktop shim for Android's [Looper].
 */
class Looper private constructor() {
    companion object {
        private val mainLooper = Looper()

        @JvmStatic
        fun getMainLooper(): Looper = mainLooper

        @JvmStatic
        fun myLooper(): Looper = mainLooper
    }
}

/**
 * Desktop shim for Android's [Handler].
 * Executes `post` synchronously and schedules `postDelayed` on a daemon [java.util.concurrent.ScheduledExecutorService]
 * without blocking the caller thread (so WebView timeout timers do not block `loadUrl`/`loadDataWithBaseURL`).
 */
open class Handler(@Suppress("UNUSED_PARAMETER") looper: Looper = Looper.getMainLooper()) {
    private val scheduled = java.util.concurrent.ConcurrentHashMap<Runnable, java.util.concurrent.ScheduledFuture<*>>()

    fun post(r: Runnable): Boolean {
        r.run()
        return true
    }

    fun postDelayed(r: Runnable, delayMillis: Long): Boolean {
        if (delayMillis <= 0L) {
            r.run()
            return true
        }
        val future = scheduler.schedule(
            {
                scheduled.remove(r)
                r.run()
            },
            delayMillis,
            java.util.concurrent.TimeUnit.MILLISECONDS,
        )
        scheduled[r] = future
        return true
    }

    fun removeCallbacks(r: Runnable) {
        scheduled.remove(r)?.cancel(false)
    }

    fun removeCallbacksAndMessages(@Suppress("UNUSED_PARAMETER") token: Any?) {
        for ((key, future) in scheduled) {
            future.cancel(false)
            scheduled.remove(key)
        }
    }

    companion object {
        private val scheduler = java.util.concurrent.Executors.newSingleThreadScheduledExecutor { runnable ->
            Thread(runnable, "dmanga-handler-timer").apply { isDaemon = true }
        }
    }
}
