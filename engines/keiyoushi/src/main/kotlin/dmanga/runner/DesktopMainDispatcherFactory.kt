package dmanga.runner

import kotlinx.coroutines.InternalCoroutinesApi
import kotlinx.coroutines.MainCoroutineDispatcher
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.internal.MainDispatcherFactory
import java.util.concurrent.Executors
import kotlin.coroutines.CoroutineContext

/**
 * Provides `Dispatchers.Main` on desktop JVM using a daemon single-thread executor
 * so extensions calling `withContext(Dispatchers.Main)` for WebView operations work
 * without starting an AWT Event Dispatch Thread that would block process exit.
 */
@OptIn(InternalCoroutinesApi::class)
class DesktopMainDispatcherFactory : MainDispatcherFactory {
    override val loadPriority: Int = 100

    override fun createDispatcher(allFactories: List<MainDispatcherFactory>): MainCoroutineDispatcher =
        DesktopMainDispatcher

    private object DesktopMainDispatcher : MainCoroutineDispatcher() {
        private val delegate = Executors.newSingleThreadExecutor { runnable ->
            Thread(runnable, "dmanga-main-dispatcher").apply { isDaemon = true }
        }.asCoroutineDispatcher()

        override val immediate: MainCoroutineDispatcher get() = this

        override fun dispatch(context: CoroutineContext, block: Runnable) {
            delegate.dispatch(context, block)
        }
    }
}
