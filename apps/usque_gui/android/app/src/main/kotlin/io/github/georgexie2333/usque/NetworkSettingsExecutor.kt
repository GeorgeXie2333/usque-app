package io.github.georgexie2333.usque

import java.util.concurrent.Executor
import java.util.concurrent.Executors

/** All settings writes share this FIFO. Only an identical passive tail may be replaced. */
internal class NetworkSettingsExecutor : Executor {
    private class Pending(
        val generation: Long,
        val profile: String,
        var task: Runnable,
    )

    private val worker = Executors.newSingleThreadExecutor()
    private var pending: Pending? = null

    // Service-local counters for debugger inspection. No profile or session labels.
    var observations = 0L
        private set
    var coalesced = 0L
        private set

    @Synchronized
    override fun execute(command: Runnable) {
        barrier()
        worker.execute(command)
    }

    /** Also fence hot reconfigurations that use the separate engine executor. */
    @Synchronized
    fun barrier() {
        pending = null
    }

    @Synchronized
    fun observe(
        generation: Long,
        passiveProfile: String?,
        task: Runnable,
    ) {
        observations++
        if (passiveProfile == null) return execute(task)
        val tail = pending
        if (tail != null && tail.generation == generation && tail.profile === passiveProfile) {
            tail.task = task
            coalesced++
            return
        }
        val item = Pending(generation, passiveProfile, task)
        worker.execute {
            val latest =
                synchronized(this) {
                    if (pending === item) pending = null
                    item.task
                }
            latest.run()
        }
        pending = item
    }

    @Synchronized
    fun shutdownNow() {
        barrier()
        worker.shutdownNow()
    }
}
