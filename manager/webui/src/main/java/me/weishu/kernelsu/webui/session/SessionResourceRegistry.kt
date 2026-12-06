package me.weishu.kernelsu.webui.session

import android.util.Log
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.Closeable
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Tracks the [Closeable] resources (streams, spawn shells, the file system) a session owns and
 * releases them off the main thread exactly once. Regular resources are closed before finalizers.
 */
internal class SessionResourceRegistry {
    private val lock = Any()
    private val resources = LinkedHashSet<Closeable>()
    private val finalizers = LinkedHashSet<Closeable>()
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

    /** Registers a finalizer resource to be closed after all regular resources have finished closing. */
    fun registerFinalizer(resource: Closeable): Boolean = synchronized(lock) {
        if (disposed.get()) {
            false
        } else {
            finalizers.add(resource)
            true
        }
    }

    /** Drains and closes every registered resource on [scope], then finalizers; safe to call more than once. */
    fun disposeAllAsync(scope: CoroutineScope): Job {
        val resourceSnapshot: List<Closeable>
        val finalizerSnapshot: List<Closeable>
        val job: Job
        synchronized(lock) {
            if (!disposed.compareAndSet(false, true)) return disposeJob!!
            resourceSnapshot = resources.toList()
            resources.clear()
            finalizerSnapshot = finalizers.toList()
            finalizers.clear()
            job = scope.launch(start = CoroutineStart.LAZY) {
                withContext(NonCancellable) {
                    resourceSnapshot.forEach(::closeQuietly)
                    finalizerSnapshot.forEach(::closeQuietly)
                }
            }
            disposeJob = job
        }
        job.start()
        return job
    }

    private fun closeQuietly(resource: Closeable) {
        runCatching { resource.close() }
            .onFailure { Log.w(TAG, "Failed to close session resource", it) }
    }

    companion object {
        private const val TAG = "SessionResourceRegistry"
    }
}
