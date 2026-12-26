package io.github.georgexie2333.usque

import java.util.concurrent.CompletableFuture

/** A UI disconnect is not evidence that the native worker finished cleanup. */
internal class NativeStopTracker {
    private var nextTicket = 0L
    private var lastResult = 0L
    private var pending = 0
    private var unconfirmed = false
    private var joining: CompletableFuture<Boolean>? = null

    /**
     * The startup worker and the stop executor can retire the same native
     * owner concurrently. Only worker threads wait, never the main looper.
     * A completed result must never authorize a future owner's teardown.
     */
    fun stopOnce(stop: () -> Boolean): Boolean {
        val result = CompletableFuture<Boolean>()
        val active =
            synchronized(this) {
                joining.also { if (it == null) joining = result }
            }
        if (active != null) return active.join()
        val confirmed = runCatching(stop).getOrDefault(false)
        synchronized(this) {
            joining = null
            result.complete(confirmed)
        }
        return confirmed
    }

    @Synchronized
    fun begin(): Long {
        pending++
        return ++nextTicket
    }

    @Synchronized
    fun complete(
        ticket: Long,
        confirmed: Boolean,
    ) {
        check(pending > 0)
        pending--
        if (ticket >= lastResult) {
            lastResult = ticket
            unconfirmed = !confirmed
        }
    }

    @Synchronized
    fun pendingCleanup(): Boolean = pending != 0 || unconfirmed
}
