package android.graphics.drawable

/**
 * Minimal desktop shims for Android's [Drawable] and [ColorDrawable].
 */
abstract class Drawable

open class ColorDrawable(var color: Int = 0) : Drawable() {
    constructor() : this(0)
}
