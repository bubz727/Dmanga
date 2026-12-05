package android.content.res

import android.util.DisplayMetrics

/**
 * Minimal desktop shim for Android's [Resources].
 */
open class Resources {
    val displayMetrics: DisplayMetrics = DisplayMetrics()

    companion object {
        private val systemResources = Resources()

        @JvmStatic
        fun getSystem(): Resources = systemResources
    }
}
