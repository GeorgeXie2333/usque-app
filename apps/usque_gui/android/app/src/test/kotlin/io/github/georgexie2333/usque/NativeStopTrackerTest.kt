package io.github.georgexie2333.usque

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.FutureTask
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

class NativeStopTrackerTest {
    @Test
    fun simultaneousStartupRetirementAndDisconnectShareOnlyTheCurrentJoin() {
        for (confirmed in listOf(true, false)) {
            val tracker = NativeStopTracker()
            val entered = CountDownLatch(1)
            val release = CountDownLatch(1)
            val calls = AtomicInteger()

            fun retire() =
                tracker.stopOnce {
                    calls.incrementAndGet()
                    entered.countDown()
                    release.await(5, TimeUnit.SECONDS) && confirmed
                }
            val first = FutureTask(::retire)
            val second = FutureTask(::retire)
            Thread(first).start()
            assertTrue(entered.await(5, TimeUnit.SECONDS))
            val waiting = Thread(second).apply { start() }
            val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(3)
            while (waiting.state != Thread.State.WAITING && System.nanoTime() < deadline) {
                Thread.yield()
            }
            release.countDown()
            assertTrue(first.get(5, TimeUnit.SECONDS) == confirmed)
            assertTrue(second.get(5, TimeUnit.SECONDS) == confirmed)
            assertTrue(calls.get() == 1)
            assertTrue(tracker.stopOnce { true })
        }
    }

    @Test
    fun queuedAndUnconfirmedStopsRemainPendingUntilConfirmed() {
        val tracker = NativeStopTracker()
        assertFalse(tracker.pendingCleanup())
        val first = tracker.begin()
        val second = tracker.begin()
        tracker.complete(first, true)
        assertTrue(tracker.pendingCleanup())
        tracker.complete(second, false)
        assertTrue(tracker.pendingCleanup())
        tracker.complete(tracker.begin(), true)
        assertFalse(tracker.pendingCleanup())
    }

    @Test
    fun oldCompletionCannotClearNewerUnconfirmedStop() {
        val tracker = NativeStopTracker()
        val first = tracker.begin()
        val second = tracker.begin()
        tracker.complete(second, false)
        tracker.complete(first, true)
        assertTrue(tracker.pendingCleanup())
    }
}
