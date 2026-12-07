package android.widget

import android.content.Context
import android.text.TextWatcher
import android.view.View
import android.view.ViewGroup

/**
 * Minimal desktop shims for Android widget classes referenced by extension preference bindings.
 */
open class TextView(context: Context? = null) : View(context) {
    var text: CharSequence? = null
    var error: CharSequence? = null
    var hint: CharSequence? = null

    fun addTextChangedListener(watcher: TextWatcher) {
        // No-op in headless desktop runner.
    }
}

open class EditText(context: Context? = null) : TextView(context)

open class Button(context: Context? = null) : TextView(context)

open class FrameLayout(context: Context? = null) : ViewGroup(context) {
    open class LayoutParams(
        width: Int,
        height: Int,
        @JvmField var gravity: Int = -1,
    ) : ViewGroup.LayoutParams(width, height) {
        constructor(width: Int, height: Int) : this(width, height, -1)
    }
}
