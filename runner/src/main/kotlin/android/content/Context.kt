package android.content

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.floatOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.util.concurrent.ConcurrentHashMap

/**
 * Desktop shim for Android's [Context].
 *
 * When system property `dmanga.prefs.dir` is set, [SharedPreferences] entries are persisted
 * atomically as JSON files under that directory so extension settings survive sidecar restarts.
 */
open class Context(private val prefsDir: File? = resolveDefaultPrefsDir()) {
    private val prefsStore = ConcurrentHashMap<String, PersistentSharedPreferences>()

    open fun getApplicationContext(): Context = this

    open fun getPackageName(): String = "io.dmanga.runner"

    open fun getCacheDir(): File {
        val base = prefsDir?.parentFile ?: File(System.getProperty("java.io.tmpdir"), "dmanga")
        return File(base, "cache").apply { mkdirs() }
    }

    open fun getExternalCacheDir(): File? = getCacheDir()

    open fun getFilesDir(): File {
        val base = prefsDir?.parentFile ?: File(System.getProperty("java.io.tmpdir"), "dmanga")
        return File(base, "files").apply { mkdirs() }
    }

    open fun getDir(name: String, @Suppress("UNUSED_PARAMETER") mode: Int): File {
        val base = prefsDir?.parentFile ?: File(System.getProperty("java.io.tmpdir"), "dmanga")
        return File(base, sanitizeFileName(name)).apply { mkdirs() }
    }

    open val resources: android.content.res.Resources
        get() = android.content.res.Resources.getSystem()

    open fun getSharedPreferences(name: String, mode: Int): SharedPreferences =
        prefsStore.computeIfAbsent(name) { prefName ->
            val file = prefsDir?.let { dir ->
                dir.mkdirs()
                File(dir, "${sanitizeFileName(prefName)}.json")
            }
            PersistentSharedPreferences(file)
        }

    open fun startActivity(intent: Intent) {
        // No-op in headless desktop runner.
    }

    companion object {
        const val MODE_PRIVATE: Int = 0

        private fun resolveDefaultPrefsDir(): File? {
            val prop = System.getProperty("dmanga.prefs.dir")?.trim()
            return if (!prop.isNullOrEmpty()) File(prop) else null
        }

        private fun sanitizeFileName(name: String): String =
            name.replace(Regex("[^a-zA-Z0-9._-]"), "_")
    }
}

/**
 * Desktop shim for Android's [SharedPreferences].
 */
interface SharedPreferences {
    fun getAll(): Map<String, *>
    fun getString(key: String, defValue: String?): String?
    fun getStringSet(key: String, defValues: Set<String>?): Set<String>?
    fun getInt(key: String, defValue: Int): Int
    fun getLong(key: String, defValue: Long): Long
    fun getFloat(key: String, defValue: Float): Float
    fun getBoolean(key: String, defValue: Boolean): Boolean
    fun contains(key: String): Boolean
    fun edit(): Editor

    interface Editor {
        fun putString(key: String, value: String?): Editor
        fun putStringSet(key: String, values: Set<String>?): Editor
        fun putInt(key: String, value: Int): Editor
        fun putLong(key: String, value: Long): Editor
        fun putFloat(key: String, value: Float): Editor
        fun putBoolean(key: String, value: Boolean): Editor
        fun remove(key: String): Editor
        fun clear(): Editor
        fun commit(): Boolean
        fun apply()
    }
}

internal class PersistentSharedPreferences(private val backingFile: File?) : SharedPreferences {
    private val json = Json { prettyPrint = true; ignoreUnknownKeys = true }
    private val data = ConcurrentHashMap<String, Any>()

    init {
        loadFromDisk()
    }

    override fun getAll(): Map<String, *> = HashMap(data)
    override fun getString(key: String, defValue: String?): String? = data[key] as? String ?: defValue

    @Suppress("UNCHECKED_CAST")
    override fun getStringSet(key: String, defValues: Set<String>?): Set<String>? =
        (data[key] as? Set<String>) ?: defValues

    override fun getInt(key: String, defValue: Int): Int = (data[key] as? Number)?.toInt() ?: defValue
    override fun getLong(key: String, defValue: Long): Long = (data[key] as? Number)?.toLong() ?: defValue
    override fun getFloat(key: String, defValue: Float): Float = (data[key] as? Number)?.toFloat() ?: defValue
    override fun getBoolean(key: String, defValue: Boolean): Boolean = (data[key] as? Boolean) ?: defValue
    override fun contains(key: String): Boolean = data.containsKey(key)

    override fun edit(): SharedPreferences.Editor = object : SharedPreferences.Editor {
        private val pending = LinkedHashMap<String, Any?>()
        private var clearRequested = false

        override fun putString(key: String, value: String?) = apply { pending[key] = value }
        override fun putStringSet(key: String, values: Set<String>?) = apply { pending[key] = values?.toSet() }
        override fun putInt(key: String, value: Int) = apply { pending[key] = value }
        override fun putLong(key: String, value: Long) = apply { pending[key] = value }
        override fun putFloat(key: String, value: Float) = apply { pending[key] = value }
        override fun putBoolean(key: String, value: Boolean) = apply { pending[key] = value }
        override fun remove(key: String) = apply { pending[key] = null }
        override fun clear() = apply { clearRequested = true }

        override fun commit(): Boolean {
            apply()
            return true
        }

        override fun apply() {
            synchronized(this@PersistentSharedPreferences) {
                if (clearRequested) {
                    data.clear()
                }
                for ((k, v) in pending) {
                    if (v == null) data.remove(k) else data[k] = v
                }
                saveToDisk()
            }
        }
    }

    private fun loadFromDisk() {
        val file = backingFile ?: return
        if (!file.isFile) return
        runCatching {
            val root = json.parseToJsonElement(file.readText()).jsonObject
            for ((k, elem) in root) {
                decodeValue(elem)?.let { data[k] = it }
            }
        }
    }

    private fun saveToDisk() {
        val file = backingFile ?: return
        runCatching {
            file.parentFile?.mkdirs()
            val encoded = LinkedHashMap<String, JsonElement>()
            for ((k, v) in data) {
                encodeValue(v)?.let { encoded[k] = it }
            }
            val tmp = File(file.parentFile, "${file.name}.tmp")
            tmp.writeText(json.encodeToString(JsonObject.serializer(), JsonObject(encoded)))
            Files.move(tmp.toPath(), file.toPath(), StandardCopyOption.REPLACE_EXISTING)
        }
    }

    private fun encodeValue(value: Any): JsonElement? = when (value) {
        is String -> JsonPrimitive(value)
        is Boolean -> JsonPrimitive(value)
        is Int -> JsonPrimitive(value)
        is Long -> JsonPrimitive(value)
        is Float -> JsonPrimitive(value)
        is Set<*> -> JsonArray(value.filterIsInstance<String>().map { JsonPrimitive(it) })
        else -> null
    }

    private fun decodeValue(elem: JsonElement): Any? = when (elem) {
        is JsonArray -> elem.jsonArray.mapNotNull { it.jsonPrimitive.contentOrNull }.toSet()
        is JsonPrimitive -> {
            if (elem.isString) {
                elem.content
            } else {
                elem.booleanOrNull ?: elem.intOrNull ?: elem.longOrNull ?: elem.floatOrNull
            }
        }
        else -> null
    }
}

/**
 * Minimal desktop shim for Android's [ContextWrapper].
 */
open class ContextWrapper(private var base: Context? = null) : Context() {
    open fun getBaseContext(): Context? = base

    protected open fun attachBaseContext(base: Context?) {
        this.base = base
    }
}

/**
 * Minimal desktop shim for Android's [DialogInterface].
 */
interface DialogInterface {
    fun cancel() {}
    fun dismiss() {}

    fun interface OnCancelListener {
        fun onCancel(dialog: DialogInterface)
    }

    fun interface OnDismissListener {
        fun onDismiss(dialog: DialogInterface)
    }
}

/**
 * Minimal shim for Android's [Intent].
 */
open class Intent(val action: String? = null, val data: android.net.Uri? = null) {
    private val extras = HashMap<String, Any?>()
    var flags: Int = 0

    fun putExtra(name: String, value: String?): Intent = apply { extras[name] = value }
    fun putExtra(name: String, value: Int): Intent = apply { extras[name] = value }
    fun getStringExtra(name: String): String? = extras[name] as? String
    fun setFlags(flags: Int): Intent = apply { this.flags = flags }
    fun addFlags(flags: Int): Intent = apply { this.flags = this.flags or flags }

    companion object {
        const val ACTION_VIEW: String = "android.intent.action.VIEW"
        const val FLAG_ACTIVITY_NEW_TASK: Int = 0x10000000
    }
}

/**
 * Minimal shim for Android's [ActivityNotFoundException].
 */
class ActivityNotFoundException(message: String? = null) : RuntimeException(message)
