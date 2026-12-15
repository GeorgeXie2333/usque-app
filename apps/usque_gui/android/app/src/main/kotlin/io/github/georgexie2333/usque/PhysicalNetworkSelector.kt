package io.github.georgexie2333.usque

internal data class PhysicalNetworkSelection<N, L>(
    val network: N,
    val familyMask: Int,
    val linkProperties: L?,
)

/**
 * Callback updates, discovery and selection share one handler. Each discovery
 * refreshes every score, but only networks that can still win need a link read.
 */
internal class PhysicalNetworkSelector<N : Any, L : Any>(
    private val handle: (N) -> Long,
    private val familyMask: (L?) -> Int,
) {
    private class Candidate<L> {
        var score: Int? = null
        var blocked = false
        var properties: L? = null
        var needsRead = true
    }

    private val candidates = mutableMapOf<N, Candidate<L>>()

    private fun candidate(network: N): Candidate<L> = candidates.getOrPut(network) { Candidate() }

    fun available(network: N) {
        candidate(network)
    }

    fun capabilitiesChanged(
        network: N,
        score: Int?,
    ) {
        val candidate = candidate(network)
        candidate.score = score
        if (score == null) candidate.needsRead = true
    }

    fun linkChanged(
        network: N,
        properties: L,
    ) {
        val candidate = candidate(network)
        candidate.properties = properties
        candidate.needsRead = false
    }

    fun blockedChanged(
        network: N,
        blocked: Boolean,
    ) {
        val candidate = candidate(network)
        candidate.blocked = blocked
        if (blocked) candidate.needsRead = true
    }

    fun lost(network: N) {
        candidates.remove(network)
    }

    fun clear() {
        candidates.clear()
    }

    fun refresh(
        discover: () -> Set<N>,
        score: (N) -> Int?,
    ) {
        // Failed enumeration cannot prove loss. A successful enumeration can
        // recover both missing onAvailable and missing onLost callbacks.
        val networks = runCatching(discover).getOrNull() ?: return
        candidates.keys.retainAll(networks)
        for (network in networks) {
            val candidate = candidate(network)
            candidate.score = runCatching { score(network) }.getOrNull()
            candidate.needsRead = true
        }
    }

    fun choosePhysicalNetwork(
        currentHandle: Long?,
        readLink: (N) -> L?,
    ): PhysicalNetworkSelection<N, L>? {
        val ranked =
            candidates.entries
                .filter { !it.value.blocked && it.value.score != null }
                .sortedWith(
                    compareByDescending<Map.Entry<N, Candidate<L>>> { it.value.score }
                        .thenByDescending { handle(it.key) == currentHandle }
                        .thenBy { handle(it.key) },
                )
        for ((network, candidate) in ranked) {
            // Distinguish an unqueried link from an actual null result. The
            // latter retains the platform's existing unknown-family policy.
            if (candidate.needsRead) {
                candidate.properties = runCatching { readLink(network) }.getOrNull()
                candidate.needsRead = false
            }
            val properties = candidate.properties
            val mask = familyMask(properties)
            if (mask != 0) return PhysicalNetworkSelection(network, mask, properties)
        }
        return null
    }
}
