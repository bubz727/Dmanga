package android.app

import android.content.Context
import android.content.ContextWrapper
import android.content.DialogInterface
import android.content.Intent
import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import android.view.Window

/**
 * Minimal desktop shim for Android's [Application].
 * Registered in Injekt during runner bootstrap so extensions can obtain [SharedPreferences].
 */
open class Application : ContextWrapper(null) {
    interface ActivityLifecycleCallbacks {
        fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) {}
        fun onActivityStarted(activity: Activity) {}
        fun onActivityResumed(activity: Activity) {}
        fun onActivityPaused(activity: Activity) {}
        fun onActivityStopped(activity: Activity) {}
        fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) {}
        fun onActivityDestroyed(activity: Activity) {}
    }

    open fun registerActivityLifecycleCallbacks(@Suppress("UNUSED_PARAMETER") callback: ActivityLifecycleCallbacks) {}

    open fun unregisterActivityLifecycleCallbacks(@Suppress("UNUSED_PARAMETER") callback: ActivityLifecycleCallbacks) {}
}

/**
 * Minimal desktop shim for Android's [Activity] (referenced by extension URL handler activities).
 */
open class Activity : ContextWrapper(null) {
    open val intent: Intent? = null
    private val windowInstance: Window = Window()

    open fun getWindow(): Window? = windowInstance
    open fun isFinishing(): Boolean = false
    open fun isDestroyed(): Boolean = false

    protected open fun onCreate(savedInstanceState: Bundle?) {
        // No-op in desktop runner.
    }

    open fun finish() {
        // No-op in desktop runner.
    }
}

/**
 * Minimal desktop shim for Android's [Dialog].
 */
open class Dialog(
    val context: Context,
    @Suppress("UNUSED_PARAMETER") themeResId: Int = 0,
) : DialogInterface {
    private val windowInstance: Window = Window()
    private var showing: Boolean = false
    private var onCancelListener: DialogInterface.OnCancelListener? = null
    private var onDismissListener: DialogInterface.OnDismissListener? = null

    constructor(context: Context) : this(context, 0)

    open fun getWindow(): Window? = windowInstance
    open fun isShowing(): Boolean = showing
    open fun setContentView(@Suppress("UNUSED_PARAMETER") view: View) {}
    open fun setContentView(@Suppress("UNUSED_PARAMETER") view: View, @Suppress("UNUSED_PARAMETER") params: ViewGroup.LayoutParams?) {}
    open fun setCancelable(@Suppress("UNUSED_PARAMETER") flag: Boolean) {}
    open fun setCanceledOnTouchOutside(@Suppress("UNUSED_PARAMETER") cancel: Boolean) {}
    open fun setOnCancelListener(listener: DialogInterface.OnCancelListener?) {
        onCancelListener = listener
    }

    open fun setOnDismissListener(listener: DialogInterface.OnDismissListener?) {
        onDismissListener = listener
    }

    open fun show() {
        showing = true
    }

    override fun cancel() {
        showing = false
        onCancelListener?.onCancel(this)
        onDismissListener?.onDismiss(this)
    }

    override fun dismiss() {
        showing = false
        onDismissListener?.onDismiss(this)
    }
}
