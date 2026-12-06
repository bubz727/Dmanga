package android.view

import android.content.Context

/**
 * Minimal desktop shims for Android's [View], [ViewGroup], and [ViewParent].
 */
interface ViewParent {
    fun requestLayout() {}
}

open class View(val context: Context? = null) {
    var isEnabled: Boolean = true
    var visibility: Int = 0
    var parent: ViewParent? = null
    var layoutParams: ViewGroup.LayoutParams? = null
    var measuredWidth: Int = 0
        protected set
    var measuredHeight: Int = 0
        protected set

    open fun measure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        measuredWidth = MeasureSpec.getSize(widthMeasureSpec)
        measuredHeight = MeasureSpec.getSize(heightMeasureSpec)
    }

    open fun layout(l: Int, t: Int, r: Int, b: Int) {
        measuredWidth = r - l
        measuredHeight = b - t
    }

    object MeasureSpec {
        const val UNSPECIFIED: Int = 0
        const val EXACTLY: Int = 1 shl 30
        const val AT_MOST: Int = 2 shl 30
        private const val MODE_MASK: Int = 0x3 shl 30

        @JvmStatic
        fun makeMeasureSpec(size: Int, mode: Int): Int = (size and MODE_MASK.inv()) or (mode and MODE_MASK)

        @JvmStatic
        fun getSize(measureSpec: Int): Int = measureSpec and MODE_MASK.inv()
    }
}

open class ViewGroup(context: Context? = null) : View(context), ViewParent {
    open class LayoutParams(var width: Int, var height: Int) {
        companion object {
            const val MATCH_PARENT: Int = -1
            const val WRAP_CONTENT: Int = -2
        }
    }

    open fun removeView(view: View?) {}
    open fun addView(view: View?) {}
    open fun addView(view: View?, params: LayoutParams?) {}
}

/**
 * Minimal desktop shims for Android's [Window] and [WindowManager.LayoutParams].
 */
open class Window {
    private var attributes: WindowManager.LayoutParams = WindowManager.LayoutParams()

    open fun getAttributes(): WindowManager.LayoutParams = attributes
    open fun setAttributes(attrs: WindowManager.LayoutParams?) {
        if (attrs != null) attributes = attrs
    }

    open fun setLayout(@Suppress("UNUSED_PARAMETER") width: Int, @Suppress("UNUSED_PARAMETER") height: Int) {}
    open fun setBackgroundDrawable(@Suppress("UNUSED_PARAMETER") drawable: android.graphics.drawable.Drawable?) {}
    open fun addFlags(@Suppress("UNUSED_PARAMETER") flags: Int) {}
    open fun clearFlags(@Suppress("UNUSED_PARAMETER") flags: Int) {}
    open fun requestFeature(@Suppress("UNUSED_PARAMETER") featureId: Int): Boolean = true

    companion object {
        const val FEATURE_NO_TITLE: Int = 1
    }
}

interface WindowManager {
    open class LayoutParams(
        width: Int = ViewGroup.LayoutParams.MATCH_PARENT,
        height: Int = ViewGroup.LayoutParams.MATCH_PARENT,
    ) : ViewGroup.LayoutParams(width, height) {
        @JvmField
        var flags: Int = 0

        @JvmField
        var gravity: Int = 0

        @JvmField
        var dimAmount: Float = 0f

        companion object {
            const val FLAG_DIM_BEHIND: Int = 0x00000002
            const val FLAG_NOT_TOUCH_MODAL: Int = 0x00000020
            const val FLAG_LAYOUT_IN_SCREEN: Int = 0x00000100
        }
    }
}
