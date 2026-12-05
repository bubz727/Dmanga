package android.widget

import android.content.Context
import android.text.TextWatcher
import android.view.View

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
