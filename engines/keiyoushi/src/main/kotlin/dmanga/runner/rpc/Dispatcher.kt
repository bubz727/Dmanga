package dmanga.runner.rpc

import dmanga.runner.loader.ExtensionManager
import eu.kanade.tachiyomi.network.GET
import eu.kanade.tachiyomi.network.awaitSuccess
import eu.kanade.tachiyomi.source.CatalogueSource
import eu.kanade.tachiyomi.source.model.Filter
import eu.kanade.tachiyomi.source.model.Page
import eu.kanade.tachiyomi.source.model.SChapter
import eu.kanade.tachiyomi.source.model.SManga
import eu.kanade.tachiyomi.source.online.HttpSource
import java.io.File
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.encodeToJsonElement
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

/**
 * Dispatches JSON-RPC 2.0 requests to [ExtensionManager] and loaded [CatalogueSource]s.
 *
 * Invariant: every invocation catches [Throwable] so missing Android APIs or broken extensions
 * return structured JSON-RPC error frames instead of crashing the sidecar process.
 */
class Dispatcher(
    private val extensions: ExtensionManager,
    private val json: Json,
) {
    var shutdownRequested: Boolean = false
        private set

    suspend fun handle(request: RpcRequest): RpcResponse {
        return try {
            val result: JsonElement = when (request.method) {
                "system.ping" -> json.encodeToJsonElement(
                    PingResult(
                        status = "ok",
                        jvmVersion = System.getProperty("java.version") ?: "unknown",
                        extLib = "1.6",
                    ),
                )

                "system.shutdown" -> {
                    shutdownRequested = true
                    json.encodeToJsonElement(mapOf("shutdown" to true))
                }

                "ext.load" -> handleExtLoad(request.params)
                "ext.unload" -> handleExtUnload(request.params)
                "source.popular" -> handlePopular(request.params)
                "source.latest" -> handleLatest(request.params)
                "source.filters" -> handleFilters(request.params)
                "source.search" -> handleSearch(request.params)
                "source.mangaDetails" -> handleMangaDetails(request.params)
                "source.chapters" -> handleChapters(request.params)
                "source.pages" -> handlePages(request.params)
                "source.fetchImage" -> handleFetchImage(request.params)

                else -> {
                    return RpcResponse(
                        id = request.id,
                        error = RpcError(
                            code = -32601,
                            message = "Method not found: ${request.method}",
                            data = RpcErrorData(kind = "METHOD_NOT_FOUND", exception = "NoSuchMethod"),
                        ),
                    )
                }
            }
            RpcResponse(id = request.id, result = result)
        } catch (t: Throwable) {
            val kind = when (t) {
                is NoSuchMethodError,
                is NoSuchFieldError,
                is NoClassDefFoundError,
                is ClassNotFoundException -> "EXT_COMPAT_ERROR"
                is IllegalArgumentException -> "INVALID_PARAMS"
                else -> "EXT_RUNTIME_ERROR"
            }
            RpcResponse(
                id = request.id,
                error = RpcError(
                    code = -32000,
                    message = t.message ?: t::class.java.name,
                    data = RpcErrorData(kind = kind, exception = t::class.java.name),
                ),
            )
        }
    }

    private fun handleExtLoad(params: JsonObject): JsonElement {
        val pkg = params.requireString("pkg")
        val jarPath = params.requireString("jarPath")
        val sources = extensions.load(pkg, jarPath).map { it.toDto() }
        return json.encodeToJsonElement(LoadExtResult(sources))
    }

    private fun handleExtUnload(params: JsonObject): JsonElement {
        val pkg = params.requireString("pkg")
        return json.encodeToJsonElement(UnloadExtResult(extensions.unload(pkg)))
    }

    private suspend fun handlePopular(params: JsonObject): JsonElement {
        val source = extensions.getSource(params.requireSourceId())
        val page = params.optionalInt("page", 1)
        val res = source.getPopularManga(page)
        return json.encodeToJsonElement(
            MangasPageDto(res.mangas.map { it.toDto() }, res.hasNextPage),
        )
    }

    private suspend fun handleLatest(params: JsonObject): JsonElement {
        val source = extensions.getSource(params.requireSourceId())
        val page = params.optionalInt("page", 1)
        val res = source.getLatestUpdates(page)
        return json.encodeToJsonElement(
            MangasPageDto(res.mangas.map { it.toDto() }, res.hasNextPage),
        )
    }

    private fun handleFilters(params: JsonObject): JsonElement {
        val source = extensions.getSource(params.requireSourceId())
        val filters = source.getFilterList().map { it.toFilterJson() }
        return JsonObject(mapOf("filters" to JsonArray(filters)))
    }

    private suspend fun handleSearch(params: JsonObject): JsonElement {
        val source = extensions.getSource(params.requireSourceId())
        val page = params.optionalInt("page", 1)
        val query = params.requireString("query")
        val filterList = source.getFilterList()
        val rawFilters = params["filters"] as? JsonArray
        if (rawFilters != null && rawFilters.isNotEmpty()) {
            applyFilterUpdates(filterList.list, rawFilters)
        }
        val res = source.getSearchManga(page, query, filterList)
        return json.encodeToJsonElement(
            MangasPageDto(res.mangas.map { it.toDto() }, res.hasNextPage),
        )
    }

    private suspend fun handleMangaDetails(params: JsonObject): JsonElement {
        val source = extensions.getSource(params.requireSourceId())
        val mangaUrl = params.requireString("mangaUrl")
        val seed = SManga.create().apply {
            url = mangaUrl
            memo = params.optionalJsonObject("memo")
        }
        val updated = source.getMangaUpdate(
            manga = seed,
            chapters = emptyList(),
            fetchDetails = true,
            fetchChapters = false,
        )
        return json.encodeToJsonElement(updated.manga.toDto())
    }

    private suspend fun handleChapters(params: JsonObject): JsonElement {
        val source = extensions.getSource(params.requireSourceId())
        val mangaUrl = params.requireString("mangaUrl")
        val seed = SManga.create().apply {
            url = mangaUrl
            memo = params.optionalJsonObject("memo")
        }
        val updated = source.getMangaUpdate(
            manga = seed,
            chapters = emptyList(),
            fetchDetails = false,
            fetchChapters = true,
        )
        val chapters = updated.chapters.map { ch ->
            ChapterDto(
                url = ch.url,
                name = ch.name,
                number = ch.chapter_number,
                dateUpload = ch.date_upload,
                scanlator = ch.scanlator,
                memo = ch.memo,
            )
        }
        return json.encodeToJsonElement(ChaptersResult(chapters))
    }

    private suspend fun handlePages(params: JsonObject): JsonElement {
        val source = extensions.getSource(params.requireSourceId())
        val chapterUrl = params.requireString("chapterUrl")
        val chapter = SChapter.create().apply {
            url = chapterUrl
            memo = params.optionalJsonObject("memo")
        }
        val sourceHeaders = if (source is HttpSource) {
            source.headers.toMultimap().mapValues { it.value.joinToString(", ") }
        } else {
            emptyMap()
        }
        val needsProviderFetch = source is HttpSource && hasCustomImageInterceptor(source)
        val pages = source.getPageList(chapter).mapIndexed { idx, page ->
            val resolvedImageUrl = if (page.imageUrl == null && source is HttpSource) {
                runCatching { source.getImageUrl(page) }.getOrNull()
            } else {
                page.imageUrl
            }
            PageDto(
                index = idx,
                url = page.url,
                imageUrl = resolvedImageUrl,
                headers = sourceHeaders,
                requiresProviderFetch = needsProviderFetch,
            )
        }
        return json.encodeToJsonElement(PagesResult(pages))
    }

    /**
     * Detects whether the extension registers its own OkHttp interceptor (such as GigaViewer,
     * Comici, or Comic-Walker image descramblers) inside its isolated classloader.
     */
    private fun hasCustomImageInterceptor(source: HttpSource): Boolean {
        val extLoader = source.javaClass.classLoader ?: return false
        val allInterceptors = source.client.interceptors + source.client.networkInterceptors
        return allInterceptors.any { interceptor ->
            val cls = interceptor.javaClass
            cls.classLoader === extLoader && !cls.name.startsWith("keiyoushi.")
        }
    }

    /**
     * Fetches a page image through the source's OkHttp client (executing any custom imageInterceptor
     * or Bitmap tile descrambler) and writes the raw bytes directly to `destPath` on disk.
     */
    private suspend fun handleFetchImage(params: JsonObject): JsonElement {
        val source = extensions.getSource(params.requireSourceId())
        val httpSource = source as? HttpSource
            ?: throw IllegalArgumentException("Source ${source.id} is not an HttpSource")
        val imageUrl = params.requireString("imageUrl")
        val destPath = params.requireString("destPath")
        val pageUrl = params["pageUrl"]?.jsonPrimitive?.content ?: ""
        val pageIndex = params.optionalInt("index", 0)

        val page = Page(index = pageIndex, url = pageUrl, imageUrl = imageUrl)
        val request = invokeImageRequest(httpSource, page)
        val destFile = File(destPath)
        destFile.parentFile?.mkdirs()

        httpSource.client.newCall(request).awaitSuccess().use { resp ->
            val body = resp.body
            val contentType = resp.header("Content-Type")
            val written = destFile.outputStream().use { out ->
                body.byteStream().copyTo(out)
            }
            return json.encodeToJsonElement(
                FetchImageResult(
                    savedPath = destFile.absolutePath,
                    bytes = written,
                    contentType = contentType,
                ),
            )
        }
    }

    private fun invokeImageRequest(source: HttpSource, page: Page): okhttp3.Request {
        // Call protected HttpSource.imageRequest(Page) via reflection so custom extension overrides run.
        var clazz: Class<*>? = source.javaClass
        while (clazz != null) {
            val method = runCatching { clazz.getDeclaredMethod("imageRequest", Page::class.java) }.getOrNull()
            if (method != null) {
                method.isAccessible = true
                return method.invoke(source, page) as okhttp3.Request
            }
            clazz = clazz.superclass
        }
        return GET(page.imageUrl!!, source.headers)
    }

    private fun CatalogueSource.toDto(): SourceDto = SourceDto(
        id = id.toString(),
        name = name,
        lang = lang,
        baseUrl = if (this is HttpSource) getHomeUrl() else "",
        supportsLatest = supportsLatest,
    )

    private fun SManga.toDto(): MangaDto = MangaDto(
        url = url,
        title = title,
        thumbnailUrl = thumbnail_url,
        author = author,
        artist = artist,
        description = description,
        genres = genre
            ?.split(",")
            ?.map { it.trim() }
            ?.filter { it.isNotEmpty() }
            ?: emptyList(),
        status = mapStatus(status),
        memo = memo,
    )

    private fun mapStatus(status: Int): String = when (status) {
        SManga.ONGOING -> "ONGOING"
        SManga.COMPLETED -> "COMPLETED"
        SManga.LICENSED -> "LICENSED"
        SManga.PUBLISHING_FINISHED -> "PUBLISHING_FINISHED"
        SManga.CANCELLED -> "CANCELLED"
        SManga.ON_HIATUS -> "ON_HIATUS"
        else -> "UNKNOWN"
    }

    private fun JsonObject.requireString(key: String): String =
        this[key]?.jsonPrimitive?.content
            ?: throw IllegalArgumentException("Missing required string parameter: $key")

    private fun JsonObject.requireSourceId(): Long =
        requireString("sourceId").toLongOrNull()
            ?: throw IllegalArgumentException("Invalid sourceId parameter")

    private fun JsonObject.optionalInt(key: String, default: Int): Int =
        this[key]?.jsonPrimitive?.intOrNull ?: default

    private fun JsonObject.optionalJsonObject(key: String): JsonObject =
        runCatching { this[key]?.jsonObject }.getOrNull() ?: JsonObject(emptyMap())

    private fun Filter<*>.toFilterJson(): JsonObject = when (this) {
        is Filter.Header -> JsonObject(
            mapOf(
                "type" to JsonPrimitive("header"),
                "name" to JsonPrimitive(name),
            ),
        )
        is Filter.Separator -> JsonObject(
            mapOf(
                "type" to JsonPrimitive("separator"),
                "name" to JsonPrimitive(name),
            ),
        )
        is Filter.Text -> JsonObject(
            mapOf(
                "type" to JsonPrimitive("text"),
                "name" to JsonPrimitive(name),
                "state" to JsonPrimitive(state),
            ),
        )
        is Filter.CheckBox -> JsonObject(
            mapOf(
                "type" to JsonPrimitive("checkBox"),
                "name" to JsonPrimitive(name),
                "state" to JsonPrimitive(state),
            ),
        )
        is Filter.TriState -> JsonObject(
            mapOf(
                "type" to JsonPrimitive("triState"),
                "name" to JsonPrimitive(name),
                "state" to JsonPrimitive(state),
            ),
        )
        is Filter.Select<*> -> JsonObject(
            mapOf(
                "type" to JsonPrimitive("select"),
                "name" to JsonPrimitive(name),
                "values" to JsonArray(values.map { JsonPrimitive(it.toString()) }),
                "state" to JsonPrimitive(state),
            ),
        )
        is Filter.Sort -> JsonObject(
            mapOf(
                "type" to JsonPrimitive("sort"),
                "name" to JsonPrimitive(name),
                "values" to JsonArray(values.map { JsonPrimitive(it) }),
                "index" to (state?.index?.let(::JsonPrimitive) ?: JsonNull),
                "ascending" to JsonPrimitive(state?.ascending ?: false),
            ),
        )
        is Filter.Group<*> -> JsonObject(
            mapOf(
                "type" to JsonPrimitive("group"),
                "name" to JsonPrimitive(name),
                "items" to JsonArray(
                    state.filterIsInstance<Filter<*>>().map { it.toFilterJson() },
                ),
            ),
        )
    }

    private fun applyFilterUpdates(targets: List<Filter<*>>, updates: JsonArray) {
        val count = minOf(targets.size, updates.size)
        for (i in 0 until count) {
            val obj = runCatching { updates[i].jsonObject }.getOrNull() ?: continue
            when (val target = targets[i]) {
                is Filter.Text -> {
                    obj["state"]?.jsonPrimitive?.contentOrNull?.let { target.state = it }
                }
                is Filter.CheckBox -> {
                    obj["state"]?.jsonPrimitive?.booleanOrNull?.let { target.state = it }
                }
                is Filter.TriState -> {
                    obj["state"]?.jsonPrimitive?.intOrNull?.let {
                        target.state = it.coerceIn(Filter.TriState.STATE_IGNORE, Filter.TriState.STATE_EXCLUDE)
                    }
                }
                is Filter.Select<*> -> {
                    val maxIdx = (target.values.size - 1).coerceAtLeast(0)
                    obj["state"]?.jsonPrimitive?.intOrNull?.let {
                        target.state = it.coerceIn(0, maxIdx)
                    }
                }
                is Filter.Sort -> {
                    val maxIdx = (target.values.size - 1).coerceAtLeast(0)
                    val idx = obj["index"]?.jsonPrimitive?.intOrNull
                    val asc = obj["ascending"]?.jsonPrimitive?.booleanOrNull ?: false
                    target.state = idx?.let { Filter.Sort.Selection(it.coerceIn(0, maxIdx), asc) }
                }
                is Filter.Group<*> -> {
                    val childUpdates = runCatching { obj["items"]?.jsonArray }.getOrNull() ?: continue
                    val children = target.state.filterIsInstance<Filter<*>>()
                    applyFilterUpdates(children, childUpdates)
                }
                is Filter.Header, is Filter.Separator -> {}
            }
        }
    }
}
