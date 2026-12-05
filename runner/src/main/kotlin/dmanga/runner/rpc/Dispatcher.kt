package dmanga.runner.rpc

import dmanga.runner.loader.ExtensionManager
import eu.kanade.tachiyomi.source.CatalogueSource
import eu.kanade.tachiyomi.source.model.FilterList
import eu.kanade.tachiyomi.source.model.SChapter
import eu.kanade.tachiyomi.source.model.SManga
import eu.kanade.tachiyomi.source.online.HttpSource
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.encodeToJsonElement
import kotlinx.serialization.json.intOrNull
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
                "source.search" -> handleSearch(request.params)
                "source.mangaDetails" -> handleMangaDetails(request.params)
                "source.chapters" -> handleChapters(request.params)
                "source.pages" -> handlePages(request.params)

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

    private suspend fun handleSearch(params: JsonObject): JsonElement {
        val source = extensions.getSource(params.requireSourceId())
        val page = params.optionalInt("page", 1)
        val query = params.requireString("query")
        val res = source.getSearchManga(page, query, FilterList())
        return json.encodeToJsonElement(
            MangasPageDto(res.mangas.map { it.toDto() }, res.hasNextPage),
        )
    }

    private suspend fun handleMangaDetails(params: JsonObject): JsonElement {
        val source = extensions.getSource(params.requireSourceId())
        val mangaUrl = params.requireString("mangaUrl")
        val seed = SManga.create().apply { url = mangaUrl }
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
        val seed = SManga.create().apply { url = mangaUrl }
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
            )
        }
        return json.encodeToJsonElement(ChaptersResult(chapters))
    }

    private suspend fun handlePages(params: JsonObject): JsonElement {
        val source = extensions.getSource(params.requireSourceId())
        val chapterUrl = params.requireString("chapterUrl")
        val chapter = SChapter.create().apply { url = chapterUrl }
        val sourceHeaders = if (source is HttpSource) {
            source.headers.toMultimap().mapValues { it.value.joinToString(", ") }
        } else {
            emptyMap()
        }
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
            )
        }
        return json.encodeToJsonElement(PagesResult(pages))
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
}
