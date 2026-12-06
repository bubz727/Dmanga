package android.content.res

import android.os.LocaleList
import android.util.DisplayMetrics
import java.util.Locale

/**
 * Minimal desktop shim for Android's [Configuration].
 */
open class Configuration {
    @JvmField
    var locale: Locale = Locale.getDefault()

    @JvmField
    var uiMode: Int = 0

    open fun getLocales(): LocaleList = LocaleList.getDefault()
}

/**
 * Minimal desktop shim for Android's [Resources].
 */
open class Resources {
    val displayMetrics: DisplayMetrics = DisplayMetrics()
    val configuration: Configuration = Configuration()

    companion object {
        private val systemResources = Resources()

        @JvmStatic
        fun getSystem(): Resources = systemResources
    }
}
