package android.view

import android.content.Context

/**
 * Minimal desktop shim for Android's [View].
 */
open class View(val context: Context? = null) {
    var isEnabled: Boolean = true
    var visibility: Int = 0
}
