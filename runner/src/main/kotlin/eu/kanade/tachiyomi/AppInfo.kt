package eu.kanade.tachiyomi

/**
 * Host application metadata exposed to Keiyoushi extensions.
 */
object AppInfo {
    fun getVersionCode(): Int = 1

    fun getVersionName(): String = "2.0.0-alpha.1"
}
