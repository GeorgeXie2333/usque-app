package io.github.georgexie2333.usque

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class PhysicalNetworkSelectorTest {
    private data class Link(
        val mask: Int,
        val dns: String = "",
    )

    private val selector = PhysicalNetworkSelector<Long, Link>({ it }, { it?.mask ?: (FAMILY_IPV4 or FAMILY_IPV6) })
    private val reads = mutableListOf<Long>()
    private val links = mutableMapOf(11L to Link(3), 22L to Link(1), 33L to Link(2))

    private fun select(currentHandle: Long? = null): PhysicalNetworkSelection<Long, Link>? =
        selector.choosePhysicalNetwork(currentHandle) { network ->
            reads.add(network)
            links[network]
        }

    @Test
    fun keepsCurrentNetworkOnTieAndOnlyReadsTheWinningLink() {
        selector.refresh({ setOf(33L, 22L, 11L) }, { 130 })
        assertEquals(PhysicalNetworkSelection(22L, 1, Link(1)), select(22))
        assertEquals(listOf(22L), reads)
        selector.lost(22)
        assertEquals(11L, select(22)?.network)
        assertEquals(listOf(22L, 11L), reads)
    }

    @Test
    fun routeLessCandidatesFallThroughUntilThereIsNoUsableNetwork() {
        selector.refresh({ setOf(11L, 22L, 33L) }, { if (it == 11L) 140 else 120 })
        links[11L] = Link(0)
        assertEquals(PhysicalNetworkSelection(33L, 2, Link(2)), select(33))
        assertEquals(listOf(11L, 33L), reads)
        selector.linkChanged(33, Link(0))
        selector.linkChanged(22, Link(0))
        assertNull(select(33))
        assertEquals(listOf(11L, 33L), reads)
    }

    @Test
    fun pollingDiscoversMissedChangesAndReadsFreshFamilyAndDnsWhenTheWinnerChanges() {
        selector.refresh({ setOf(11L, 22L) }, { if (it == 11L) 130 else 120 })
        assertEquals(11L, select()?.network)
        val changed = Link(FAMILY_IPV6, "fe80::1|7")
        links[11L] = changed
        selector.refresh({ setOf(11L, 22L) }, { if (it == 11L) 120 else 130 })
        assertEquals(22L, select(11)?.network)
        assertEquals(listOf(11L, 22L), reads)
        selector.lost(22)
        assertEquals(PhysicalNetworkSelection(11L, FAMILY_IPV6, changed), select(22))
        assertEquals(listOf(11L, 22L, 11L), reads)

        selector.refresh({ setOf(33L) }, { 120 })
        assertEquals(33L, select(11)?.network)
        selector.refresh({ emptySet() }, { 120 })
        assertNull(select(33))
    }

    @Test
    fun skipsIneligibleNetworksButRetainsBlockingAndEvaluatesNewlyEligibleLinksImmediately() {
        selector.available(11)
        selector.blockedChanged(11, true)
        val scored = mutableListOf<Long>()
        selector.refresh({ setOf(11L, 22L, 33L) }) {
            scored.add(it)
            if (it == 22L) null else 120
        }
        assertEquals(listOf(11L, 22L, 33L), scored)
        assertEquals(33L, select()?.network)
        assertEquals(listOf(33L), reads)
        selector.blockedChanged(11, false)
        assertEquals(11L, select()?.network)
        selector.capabilitiesChanged(22, 140)
        assertEquals(22L, select(11)?.network)
        assertEquals(listOf(33L, 11L, 22L), reads)
        selector.capabilitiesChanged(22, null)
        selector.blockedChanged(11, true)
        assertEquals(33L, select(22)?.network)
    }

    @Test
    fun newerLinkCallbackSupersedesPendingReadAndLossDropsCachedLinkAndBlock() {
        selector.refresh({ setOf(11L) }, { 130 })
        val callback = Link(FAMILY_IPV6, "fe80::1|9")
        selector.linkChanged(11, callback)
        assertEquals(PhysicalNetworkSelection(11L, FAMILY_IPV6, callback), select())
        assertEquals(emptyList<Long>(), reads)
        selector.blockedChanged(11, true)
        selector.lost(11)
        assertNull(select(11))
        selector.available(11)
        selector.capabilitiesChanged(11, 120)
        assertEquals(PhysicalNetworkSelection(11L, 3, Link(3)), select())
        assertEquals(listOf(11L), reads)
        selector.clear()
        assertNull(select())
    }

    @Test
    fun enumerationFailureKeepsCallbacksButCapabilityFailureRevokesEligibility() {
        selector.refresh({ setOf(11L) }, { 130 })
        assertEquals(11L, select()?.network)
        selector.refresh({ error("Enumeration unavailable") }, { 120 })
        assertEquals(11L, select()?.network)
        selector.refresh({ setOf(11L) }, { error("Capabilities unavailable") })
        assertNull(select(11))
        assertEquals(listOf(11L), reads)
        selector.refresh({ setOf(11L) }, { 130 })
        val unavailable = selector.choosePhysicalNetwork(11) { error("Link unavailable") }
        assertEquals(PhysicalNetworkSelection(11L, FAMILY_IPV4 or FAMILY_IPV6, null), unavailable)
        selector.refresh({ setOf(11L) }, { 130 })
        assertEquals(3, select(11)?.familyMask)
        assertEquals(listOf(11L, 11L), reads)
    }
}
