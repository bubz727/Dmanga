package android.preference

import android.content.Context
import android.content.SharedPreferences

/**
 * Desktop shim for deprecated Android [PreferenceManager].
 */
object PreferenceManager {
    @JvmStatic
    fun getDefaultSharedPreferences(context: Context): SharedPreferences =
        context.getSharedPreferences("default_preferences", Context.MODE_PRIVATE)
}
