package android.util

/**
 * Desktop shim for Android's [DisplayMetrics].
 */
class DisplayMetrics {
    @JvmField
    var widthPixels: Int = 1280

    @JvmField
    var heightPixels: Int = 720

    @JvmField
    var density: Float = 1.0f

    @JvmField
    var densityDpi: Int = 160
}
