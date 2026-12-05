package android.graphics

import java.awt.image.BufferedImage
import java.io.ByteArrayInputStream
import java.io.InputStream
import java.io.OutputStream
import javax.imageio.IIOImage
import javax.imageio.ImageIO
import javax.imageio.ImageWriteParam

/**
 * Desktop shim for Android's [Point].
 */
data class Point(@JvmField var x: Int = 0, @JvmField var y: Int = 0)

/**
 * Desktop shim for Android's [Rect].
 */
data class Rect @JvmOverloads constructor(
    @JvmField var left: Int = 0,
    @JvmField var top: Int = 0,
    @JvmField var right: Int = 0,
    @JvmField var bottom: Int = 0,
) {
    fun width(): Int = right - left
    fun height(): Int = bottom - top

    fun set(left: Int, top: Int, right: Int, bottom: Int) {
        this.left = left
        this.top = top
        this.right = right
        this.bottom = bottom
    }

    fun set(src: Rect) {
        set(src.left, src.top, src.right, src.bottom)
    }
}

/**
 * Desktop shim for Android's [RectF].
 */
data class RectF @JvmOverloads constructor(
    @JvmField var left: Float = 0f,
    @JvmField var top: Float = 0f,
    @JvmField var right: Float = 0f,
    @JvmField var bottom: Float = 0f,
) {
    fun width(): Float = right - left
    fun height(): Float = bottom - top

    fun set(left: Float, top: Float, right: Float, bottom: Float) {
        this.left = left
        this.top = top
        this.right = right
        this.bottom = bottom
    }
}

/**
 * Minimal desktop shim for Android's [Paint].
 */
class Paint {
    var isAntiAlias: Boolean = false
    var isFilterBitmap: Boolean = false
    var alpha: Int = 255
}

/**
 * Desktop shim for Android's [Bitmap], backed by [BufferedImage].
 * Supports tile descrambling pipelines used by Keiyoushi image interceptors.
 */
class Bitmap internal constructor(internal val image: BufferedImage) {
    val width: Int get() = image.width
    val height: Int get() = image.height
    var isRecycled: Boolean = false
        private set

    fun getPixel(x: Int, y: Int): Int = image.getRGB(x, y)

    fun setPixel(x: Int, y: Int, color: Int) {
        image.setRGB(x, y, color)
    }

    fun compress(format: CompressFormat, quality: Int, stream: OutputStream): Boolean {
        val formatName = when (format) {
            CompressFormat.JPEG -> "jpg"
            CompressFormat.PNG -> "png"
            CompressFormat.WEBP, CompressFormat.WEBP_LOSSY, CompressFormat.WEBP_LOSSLESS -> "png"
        }

        if (formatName == "jpg") {
            val rgb = if (image.type == BufferedImage.TYPE_INT_RGB) {
                image
            } else {
                BufferedImage(width, height, BufferedImage.TYPE_INT_RGB).also { out ->
                    val g = out.createGraphics()
                    g.drawImage(image, 0, 0, null)
                    g.dispose()
                }
            }
            val writer = ImageIO.getImageWritersByFormatName("jpg").asSequence().firstOrNull()
                ?: return ImageIO.write(rgb, "jpg", stream)
            val ios = ImageIO.createImageOutputStream(stream)
            try {
                writer.output = ios
                val param = writer.defaultWriteParam.apply {
                    if (canWriteCompressed()) {
                        compressionMode = ImageWriteParam.MODE_EXPLICIT
                        compressionQuality = (quality.coerceIn(0, 100) / 100f)
                    }
                }
                writer.write(null, IIOImage(rgb, null, null), param)
                return true
            } finally {
                ios.flush()
                writer.dispose()
            }
        }

        return ImageIO.write(image, formatName, stream)
    }

    fun recycle() {
        isRecycled = true
    }

    enum class Config {
        ALPHA_8,
        RGB_565,
        ARGB_4444,
        ARGB_8888,
        RGBA_F16,
        HARDWARE,
    }

    enum class CompressFormat {
        JPEG,
        PNG,
        WEBP,
        WEBP_LOSSY,
        WEBP_LOSSLESS,
    }

    companion object {
        @JvmStatic
        fun createBitmap(width: Int, height: Int, config: Config): Bitmap {
            val type = when (config) {
                Config.RGB_565 -> BufferedImage.TYPE_INT_RGB
                else -> BufferedImage.TYPE_INT_ARGB
            }
            return Bitmap(BufferedImage(width, height, type))
        }

        @JvmStatic
        fun createBitmap(source: Bitmap, x: Int, y: Int, width: Int, height: Int): Bitmap {
            val sub = source.image.getSubimage(x, y, width, height)
            val copy = BufferedImage(width, height, BufferedImage.TYPE_INT_ARGB)
            val g = copy.createGraphics()
            g.drawImage(sub, 0, 0, null)
            g.dispose()
            return Bitmap(copy)
        }
    }
}

/**
 * Desktop shim for Android's [Canvas], backed by [java.awt.Graphics2D].
 */
class Canvas(private val bitmap: Bitmap) {
    fun drawBitmap(source: Bitmap, left: Float, top: Float, @Suppress("UNUSED_PARAMETER") paint: Paint?) {
        val g = bitmap.image.createGraphics()
        try {
            g.drawImage(source.image, left.toInt(), top.toInt(), null)
        } finally {
            g.dispose()
        }
    }

    fun drawBitmap(source: Bitmap, src: Rect?, dst: Rect, @Suppress("UNUSED_PARAMETER") paint: Paint?) {
        val g = bitmap.image.createGraphics()
        try {
            val sx1 = src?.left ?: 0
            val sy1 = src?.top ?: 0
            val sx2 = src?.right ?: source.width
            val sy2 = src?.bottom ?: source.height
            g.drawImage(source.image, dst.left, dst.top, dst.right, dst.bottom, sx1, sy1, sx2, sy2, null)
        } finally {
            g.dispose()
        }
    }

    fun drawBitmap(source: Bitmap, src: Rect?, dst: RectF, paint: Paint?) {
        drawBitmap(
            source,
            src,
            Rect(dst.left.toInt(), dst.top.toInt(), dst.right.toInt(), dst.bottom.toInt()),
            paint,
        )
    }
}

/**
 * Desktop shim for Android's [BitmapFactory], backed by [ImageIO].
 */
object BitmapFactory {
    class Options {
        var inJustDecodeBounds: Boolean = false
        var outWidth: Int = -1
        var outHeight: Int = -1
        var inPreferredConfig: Bitmap.Config = Bitmap.Config.ARGB_8888
    }

    @JvmStatic
    @JvmOverloads
    fun decodeByteArray(data: ByteArray, offset: Int, length: Int, opts: Options? = null): Bitmap? =
        decodeStream(ByteArrayInputStream(data, offset, length), null, opts)

    @JvmStatic
    @JvmOverloads
    fun decodeStream(
        input: InputStream?,
        @Suppress("UNUSED_PARAMETER") outPadding: Rect? = null,
        opts: Options? = null,
    ): Bitmap? {
        if (input == null) return null
        val img = ImageIO.read(input) ?: return null
        if (opts != null) {
            opts.outWidth = img.width
            opts.outHeight = img.height
            if (opts.inJustDecodeBounds) {
                return null
            }
        }
        return Bitmap(img)
    }
}
