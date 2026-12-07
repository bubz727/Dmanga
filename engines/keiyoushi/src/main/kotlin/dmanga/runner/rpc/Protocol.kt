package dmanga.runner.rpc

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject

/**
 * Wire models for NDJSON JSON-RPC 2.0 communication between Rust core and JVM sidecar.
 * Must stay synchronized with `src/bridge/protocol.rs` and `prd/04-architecture-and-ipc.md`.
 */
@Serializable
data class RpcRequest(
    val jsonrpc: String = "2.0",
    val id: Long? = null,
    val method: String,
    val params: JsonObject = JsonObject(emptyMap()),
)

@Serializable
data class RpcResponse(
    val jsonrpc: String = "2.0",
    val id: Long? = null,
    val result: JsonElement? = null,
    val error: RpcError? = null,
)

@Serializable
data class RpcError(
    val code: Int,
    val message: String,
    val data: RpcErrorData? = null,
)

@Serializable
data class RpcErrorData(
    val kind: String,
    val exception: String,
)

@Serializable
data class PingResult(
    val status: String,
    val jvmVersion: String,
    val extLib: String,
)

@Serializable
data class SourceDto(
    val id: String,
    val name: String,
    val lang: String,
    val baseUrl: String,
    val supportsLatest: Boolean,
)

@Serializable
data class LoadExtResult(
    val sources: List<SourceDto>,
)

@Serializable
data class UnloadExtResult(
    val unloaded: Boolean,
)

@Serializable
data class MangaDto(
    val url: String,
    val title: String,
    val thumbnailUrl: String? = null,
    val author: String? = null,
    val artist: String? = null,
    val description: String? = null,
    val genres: List<String> = emptyList(),
    val status: String = "UNKNOWN",
    val memo: JsonObject = JsonObject(emptyMap()),
)

@Serializable
data class MangasPageDto(
    val mangas: List<MangaDto>,
    val hasNextPage: Boolean,
)

@Serializable
data class ChapterDto(
    val url: String,
    val name: String,
    val number: Float,
    val dateUpload: Long,
    val scanlator: String? = null,
    val memo: JsonObject = JsonObject(emptyMap()),
)

@Serializable
data class ChaptersResult(
    val chapters: List<ChapterDto>,
)

@Serializable
data class PageDto(
    val index: Int,
    val url: String,
    val imageUrl: String? = null,
    val headers: Map<String, String> = emptyMap(),
    val requiresProviderFetch: Boolean = false,
)

@Serializable
data class PagesResult(
    val pages: List<PageDto>,
)

@Serializable
data class FetchImageResult(
    val savedPath: String,
    val bytes: Long,
    val contentType: String?,
)
