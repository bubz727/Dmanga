package dmanga.runner.loader

import eu.kanade.tachiyomi.source.CatalogueSource
import eu.kanade.tachiyomi.source.Source
import eu.kanade.tachiyomi.source.SourceFactory
import java.io.File
import java.net.URLClassLoader
import java.util.jar.JarFile

/**
 * Manages isolated [URLClassLoader] instances for loaded Keiyoushi extension JARs.
 *
 * Invariants:
 * - Each package is loaded into its own child-first-isolated [URLClassLoader] parented to the runner's classloader.
 * - Bounded LRU eviction closes evicted classloaders to avoid file-handle and metaspace leaks on Windows/Linux.
 */
class ExtensionManager(private val maxLoadedExtensions: Int = 10) : AutoCloseable {
    private data class LoadedExtension(
        val pkg: String,
        val jarPath: String,
        val classLoader: URLClassLoader,
        val sources: List<CatalogueSource>,
    )

    private val loadedByPkg = LinkedHashMap<String, LoadedExtension>(16, 0.75f, true)
    private val sourceById = HashMap<Long, CatalogueSource>()
    /// Remembers `(pkg, jarPath)` for previously loaded sources so LRU-evicted extensions
    /// can be transparently reloaded on demand (e.g. after Global Search across >10 extensions).
    private val knownSourceOrigins = HashMap<Long, Pair<String, String>>()

    @Synchronized
    fun load(pkg: String, jarPath: String): List<CatalogueSource> {
        val existing = loadedByPkg[pkg]
        if (existing != null && existing.jarPath == jarPath) {
            return existing.sources
        }
        if (existing != null) {
            unload(pkg)
        }

        val jarFile = File(jarPath)
        require(jarFile.isFile) { "Extension JAR not found: $jarPath" }

        evictIfNeeded()

        val loader = URLClassLoader(arrayOf(jarFile.toURI().toURL()), this::class.java.classLoader)
        try {
            val sources = instantiateSources(jarFile, loader)
                .filterIsInstance<CatalogueSource>()
            require(sources.isNotEmpty()) { "No CatalogueSource instances found in $jarPath" }

            val entry = LoadedExtension(pkg, jarPath, loader, sources)
            loadedByPkg[pkg] = entry
            for (source in sources) {
                sourceById[source.id] = source
                knownSourceOrigins[source.id] = pkg to jarPath
            }
            return sources
        } catch (t: Throwable) {
            runCatching { loader.close() }
            throw t
        }
    }

    @Synchronized
    fun unload(pkg: String): Boolean = unloadInternal(pkg, forgetOrigins = true)

    private fun unloadInternal(pkg: String, forgetOrigins: Boolean): Boolean {
        val removed = loadedByPkg.remove(pkg) ?: return false
        for (source in removed.sources) {
            sourceById.remove(source.id)
            if (forgetOrigins) {
                knownSourceOrigins.remove(source.id)
            }
        }
        runCatching { removed.classLoader.close() }
        return true
    }

    @Synchronized
    fun getSource(sourceId: Long): CatalogueSource {
        sourceById[sourceId]?.let { src ->
            // Touch LRU order when accessed.
            knownSourceOrigins[sourceId]?.let { (pkg, _) -> loadedByPkg[pkg] }
            return src
        }
        val origin = knownSourceOrigins[sourceId]
            ?: throw IllegalArgumentException("Source not loaded: $sourceId")
        load(origin.first, origin.second)
        return sourceById[sourceId]
            ?: throw IllegalArgumentException("Source not loaded after reload: $sourceId")
    }

    private fun evictIfNeeded() {
        while (loadedByPkg.size >= maxLoadedExtensions) {
            val eldestKey = loadedByPkg.entries.firstOrNull()?.key ?: break
            unloadInternal(eldestKey, forgetOrigins = false)
        }
    }

    private fun instantiateSources(jarFile: File, loader: URLClassLoader): List<Source> {
        // Fast path: Keiyoushi extensionLib 1.6 KSP entry point.
        runCatching { loader.loadClass("keiyoushi.source.Generated") }
            .getOrNull()
            ?.let { generatedClass ->
                val instance = generatedClass.getDeclaredConstructor().newInstance()
                if (instance is SourceFactory) {
                    return instance.createSources()
                }
                if (instance is Source) {
                    return listOf(instance)
                }
            }

        // Fallback: scan JAR entries for non-abstract SourceFactory or Source implementations.
        val discovered = mutableListOf<Source>()
        JarFile(jarFile).use { jf ->
            val entries = jf.entries()
            while (entries.hasMoreElements()) {
                val name = entries.nextElement().name
                if (!name.endsWith(".class") || name.contains("$")) continue
                val className = name.removeSuffix(".class").replace('/', '.')
                val clazz = runCatching { loader.loadClass(className) }.getOrNull() ?: continue
                if (clazz.isInterface || java.lang.reflect.Modifier.isAbstract(clazz.modifiers)) continue

                val ctor = runCatching { clazz.getDeclaredConstructor() }.getOrNull() ?: continue
                if (SourceFactory::class.java.isAssignableFrom(clazz)) {
                    val factory = ctor.newInstance() as SourceFactory
                    discovered.addAll(factory.createSources())
                    return discovered
                }
                if (Source::class.java.isAssignableFrom(clazz)) {
                    discovered.add(ctor.newInstance() as Source)
                }
            }
        }
        return discovered
    }

    @Synchronized
    override fun close() {
        val keys = loadedByPkg.keys.toList()
        for (pkg in keys) {
            unload(pkg)
        }
    }
}
