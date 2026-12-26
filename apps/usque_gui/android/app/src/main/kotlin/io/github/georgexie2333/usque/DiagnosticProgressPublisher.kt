package io.github.georgexie2333.usque

internal class DiagnosticProgressPublisher(
    private val post: (() -> Unit) -> Unit,
    private val deliver: (Map<String, Any?>) -> Unit,
) {
    private class Progress(
        val sessionId: String,
        var event: Map<String, Any?>,
    )

    private var pending: Progress? = null

    // Each check publishes the complete catalog twice. The probe request and
    // its cleanup acknowledgement share the main queue with Flutter encoding.
    // Coalesce only consecutive, still-queued progress for the same session.
    @Synchronized
    fun publish(event: Map<String, Any?>) {
        val session = event["diagnostic_session"] as? Map<*, *>
        val id = session?.get("session_id") as? String
        if (session?.get("state") != "running" || id == null) {
            pending = null
            post { deliver(event) }
            return
        }

        val previous = pending
        if (previous != null && previous.sessionId == id) {
            previous.event = event
            return
        }

        val progress = Progress(id, event)
        pending = progress
        post {
            val latest =
                synchronized(this) {
                    if (pending === progress) pending = null
                    progress.event
                }
            deliver(latest)
        }
    }
}
