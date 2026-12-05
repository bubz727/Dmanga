package androidx.preference

import android.content.Context
import android.widget.EditText

/**
 * Minimal desktop shims for AndroidX Preference classes used by [eu.kanade.tachiyomi.source.ConfigurableSource].
 */
open class Preference(val context: Context) {
    var key: String? = null
    var title: CharSequence? = null
    var summary: CharSequence? = null
    var isEnabled: Boolean = true
    var isVisible: Boolean = true
    private var defaultValue: Any? = null
    private var changeListener: OnPreferenceChangeListener? = null

    fun setDefaultValue(defaultValue: Any?) {
        this.defaultValue = defaultValue
    }

    fun setOnPreferenceChangeListener(listener: OnPreferenceChangeListener?) {
        this.changeListener = listener
    }

    fun interface OnPreferenceChangeListener {
        fun onPreferenceChange(preference: Preference, newValue: Any?): Boolean
    }
}

class PreferenceScreen(context: Context) : Preference(context) {
    private val preferences = mutableListOf<Preference>()

    fun addPreference(preference: Preference): Boolean = preferences.add(preference)

    fun getPreferences(): List<Preference> = preferences.toList()
}

open class DialogPreference(context: Context) : Preference(context) {
    var dialogTitle: CharSequence? = null
    var dialogMessage: CharSequence? = null
}

class EditTextPreference(context: Context) : DialogPreference(context) {
    var text: String? = null
    private var bindListener: OnBindEditTextListener? = null

    fun setOnBindEditTextListener(listener: OnBindEditTextListener?) {
        this.bindListener = listener
    }

    fun interface OnBindEditTextListener {
        fun onBindEditText(editText: EditText)
    }
}

class ListPreference(context: Context) : DialogPreference(context) {
    var entries: Array<out CharSequence>? = null
    var entryValues: Array<out CharSequence>? = null
    var value: String? = null
}

class MultiSelectListPreference(context: Context) : DialogPreference(context) {
    var entries: Array<out CharSequence>? = null
    var entryValues: Array<out CharSequence>? = null
    var values: Set<String> = emptySet()
}

class SwitchPreferenceCompat(context: Context) : Preference(context) {
    var isChecked: Boolean = false
}
