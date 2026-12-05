package android.app

import android.content.Context
import android.content.Intent
import android.os.Bundle

/**
 * Minimal desktop shim for Android's [Application].
 * Registered in Injekt during runner bootstrap so extensions can obtain [SharedPreferences].
 */
open class Application : Context()

/**
 * Minimal desktop shim for Android's [Activity] (referenced by extension URL handler activities).
 */
open class Activity : Context() {
    open val intent: Intent? = null

    protected open fun onCreate(savedInstanceState: Bundle?) {
        // No-op in desktop runner.
    }

    open fun finish() {
        // No-op in desktop runner.
    }
}
