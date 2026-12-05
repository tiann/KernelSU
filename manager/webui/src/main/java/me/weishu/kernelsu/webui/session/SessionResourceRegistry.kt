package me.weishu.kernelsu.webui.session

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import java.io.Closeable
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Tracks the [Closeable] resources (streams, spawn shells, the file system) a session owns and
 * releases them off the main thread exactly once.
 */
internal class SessionResourceRegistry {
    private val lock = Any()
    private val resources = LinkedHashSet<Closeable>()
    private val disposed = AtomicBoolean(false)

    @Volatile
    private var disposeJob: Job? = null

    /** Returns false once the registry has been disposed; the caller must then close the resource. */
    fun register(resource: Closeable): Boolean = synchronized(lock) {
        if (disposed.get()) {
            false
        } else {
            resources.add(resource)
            true
        }
    }

    /** Drains and closes every registered resource on [scope]; safe to call more than once. */
    fun disposeAllAsync(scope: CoroutineScope): Job? {
        val snapshot: List<Closeable>
        synchronized(lock) {
            if (!disposed.compareAndSet(false, true)) return disposeJob
            snapshot = resources.toList()
            resources.clear()
        }
        val job = scope.launch {
            snapshot.forEach { resource -> runCatching { resource.close() } }
        }
        disposeJob = job
        return job
    }
}
