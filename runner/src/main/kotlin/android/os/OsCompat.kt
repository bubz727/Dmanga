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
