package io.github.georgexie2333.usque

import android.net.NetworkCapabilities
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.InetAddress
import java.util.concurrent.atomic.AtomicReference

class PhysicalNetworkMonitorTest {
    @Test
    fun regionalPresetRequiresBothAnIpv6DefaultRouteAndAnAddress() {
        val addresses = listOf(InetAddress.getByName("2001:db8::1"))
        assertFalse(usableRegionIpv6(FAMILY_IPV4 or FAMILY_IPV6, null))
        assertFalse(usableRegionIpv6(FAMILY_IPV4, addresses))
        assertFalse(usableRegionIpv6(FAMILY_IPV6, emptyList()))
        for (local in listOf("::", "::1", "fe80::1", "ff02::1", "192.0.2.1")) {
            assertFalse(usableRegionIpv6(FAMILY_IPV6, listOf(InetAddress.getByName(local))))
        }
        assertTrue(usableRegionIpv6(FAMILY_IPV6, addresses))
        assertTrue(usableRegionIpv6(FAMILY_IPV4 or FAMILY_IPV6, addresses))
    }

    @Test
    fun ipv6DefaultRouteWithOnlyLocalSourcesCannotAdvertisePublicDirectIpv6() {
        val both = FAMILY_IPV4 or FAMILY_IPV6
        val local = listOf("192.0.2.2", "fe80::1", "fec0::2").map(InetAddress::getByName)
        assertEquals(FAMILY_IPV4, internetFamilyMask(both, local))
        assertEquals(FAMILY_IPV4, internetFamilyMask(FAMILY_IPV4, local))
        assertEquals(both, internetFamilyMask(both, emptyList()))
        assertEquals(both, internetFamilyMask(both, local + InetAddress.getByName("2001:db8::2")))
        assertEquals(both, internetFamilyMask(both, local + InetAddress.getByName("fd00::2")))
        assertEquals(FAMILY_IPV6, internetFamilyMask(FAMILY_IPV6, local))
    }

    @Test
    fun standbyCellularCannotReplaceWifiUntilAvailableToApps() {
        val cellular =
            mutableSetOf(
                NetworkCapabilities.NET_CAPABILITY_INTERNET,
                NetworkCapabilities.NET_CAPABILITY_NOT_VPN,
                NetworkCapabilities.NET_CAPABILITY_NOT_RESTRICTED,
                NetworkCapabilities.NET_CAPABILITY_VALIDATED,
            )
        val selector = PhysicalNetworkSelector<Long, Int>({ it }, { it ?: 0 })

        fun score(): Int? {
            val foreground = NetworkCapabilities.NET_CAPABILITY_FOREGROUND in cellular
            return if (isPhysicalNetworkEligible(foreground, cellular::contains)) 120 else null
        }

        selector.refresh({ setOf(11L, 22L) }, { if (it == 11L) 130 else score() })
        assertEquals(11L, selector.choosePhysicalNetwork(null) { FAMILY_IPV4 }?.network)
        selector.lost(11)
        assertNull(selector.choosePhysicalNetwork(11) { error("Standby network must not be read") })
        cellular.add(NetworkCapabilities.NET_CAPABILITY_FOREGROUND)
        selector.capabilitiesChanged(22, score())
        assertEquals(22L, selector.choosePhysicalNetwork(null) { FAMILY_IPV4 }?.network)
        cellular.remove(NetworkCapabilities.NET_CAPABILITY_FOREGROUND)
        selector.refresh({ setOf(22L) }, { score() })
        assertNull(selector.choosePhysicalNetwork(22) { error("Missed demotion must be reconciled") })
    }

    @Test
    fun eligibilityAllowsUnvalidatedNetworksAndHandlesOlderApisWithoutForeground() {
        val caps =
            setOf(
                NetworkCapabilities.NET_CAPABILITY_INTERNET,
                NetworkCapabilities.NET_CAPABILITY_NOT_VPN,
                NetworkCapabilities.NET_CAPABILITY_NOT_RESTRICTED,
            )
        assertTrue(isPhysicalNetworkEligible(null, caps::contains))
        assertFalse(isPhysicalNetworkEligible(false, caps::contains))
        assertTrue(isPhysicalNetworkEligible(true, caps::contains))
        for (missing in caps) {
            val incomplete = caps - missing
            assertFalse(isPhysicalNetworkEligible(true, incomplete::contains))
        }
    }

    @Test
    fun recoverySnapshotDistinguishesUnknownOfflineAndUsableFamilies() {
        assertArrayEquals(longArrayOf(0, 0, 0), RecoveryNetworkSnapshot().toWire())
        assertArrayEquals(longArrayOf(4, 1, 0), RecoveryNetworkSnapshot(4, true, 0).toWire())
        val online = RecoveryNetworkSnapshot(5, true, FAMILY_IPV4 or FAMILY_IPV6)
        val wire = online.toWire()
        wire[2] = 0
        assertArrayEquals(longArrayOf(5, 1, 3), online.toWire())
        val state = AtomicReference(online)
        assertFalse(publishRecoveryNetworkSnapshot(state, RecoveryNetworkSnapshot(4, true, 0)))
        assertFalse(publishRecoveryNetworkSnapshot(state, online))
        assertTrue(publishRecoveryNetworkSnapshot(state, RecoveryNetworkSnapshot(6, true, 0)))
        assertEquals(6L, state.get().generation)
    }

    /**
     * Mirrors [PhysicalNetworkMonitor.selectUnderlyingNetwork] generation path so tests and
     * production share [hasUnderlyingSelectionChanged] + [NetworkRestartGeneration.bumpIfChanged].
     */
    private fun applySelectionChange(
        generation: NetworkRestartGeneration,
        previousHandle: Long?,
        previousFamilyMask: Int,
        selectedHandle: Long?,
        selectedFamilyMask: Int,
    ): Long? =
        generation.bumpIfChanged(
            hasUnderlyingSelectionChanged(
                previousHandle = previousHandle,
                previousFamilyMask = previousFamilyMask,
                selectedHandle = selectedHandle,
                selectedFamilyMask = selectedFamilyMask,
            ),
        )

    @Test
    fun selectionChangeDetectionDrivesGenerationBumps() {
        assertFalse(
            hasUnderlyingSelectionChanged(
                previousHandle = 11L,
                previousFamilyMask = FAMILY_IPV4 or FAMILY_IPV6,
                selectedHandle = 11L,
                selectedFamilyMask = FAMILY_IPV4 or FAMILY_IPV6,
            ),
        )
        assertTrue(
            hasUnderlyingSelectionChanged(
                previousHandle = 11L,
                previousFamilyMask = FAMILY_IPV4,
                selectedHandle = 22L,
                selectedFamilyMask = FAMILY_IPV4,
            ),
        )
        assertTrue(
            hasUnderlyingSelectionChanged(
                previousHandle = 11L,
                previousFamilyMask = FAMILY_IPV4 or FAMILY_IPV6,
                selectedHandle = 11L,
                selectedFamilyMask = FAMILY_IPV4 or FAMILY_IPV6,
                previousDnsServers = listOf("192.0.2.53|0"),
                selectedDnsServers = listOf("2001:db8::53|7"),
            ),
        )
        assertTrue(
            hasUnderlyingSelectionChanged(
                previousHandle = 11L,
                previousFamilyMask = FAMILY_IPV4,
                selectedHandle = 11L,
                selectedFamilyMask = FAMILY_IPV4 or FAMILY_IPV6,
            ),
        )
        assertTrue(
            hasUnderlyingSelectionChanged(
                previousHandle = null,
                previousFamilyMask = 0,
                selectedHandle = 5L,
                selectedFamilyMask = FAMILY_IPV4,
            ),
        )
    }

    @Test
    fun networkRestartGenerationBumpsOnlyWhenSelectionChanges() {
        val generation = NetworkRestartGeneration()
        assertEquals(0L, generation.get())

        assertNull(
            applySelectionChange(
                generation = generation,
                previousHandle = 1L,
                previousFamilyMask = 1,
                selectedHandle = 1L,
                selectedFamilyMask = 1,
            ),
        )
        assertEquals(0L, generation.get())

        assertEquals(
            1L,
            applySelectionChange(
                generation = generation,
                previousHandle = 1L,
                previousFamilyMask = 1,
                selectedHandle = 2L,
                selectedFamilyMask = 1,
            ),
        )
        assertEquals(1L, generation.get())

        assertEquals(
            2L,
            applySelectionChange(
                generation = generation,
                previousHandle = 2L,
                previousFamilyMask = FAMILY_IPV4,
                selectedHandle = 2L,
                selectedFamilyMask = FAMILY_IPV6,
            ),
        )
        assertEquals(2L, generation.get())
        // Forced rebuild paths (disconnect/clear) call bump() independently.
        assertEquals(3L, generation.bump())
        assertEquals(3L, generation.get())
    }

    @Test
    fun pureSelectorStillPrefersStableCurrentNetwork() {
        val selector = PhysicalNetworkSelector<Long, Int>({ it }, { it ?: 0 })
        selector.refresh({ setOf(11L, 22L) }, { 130 })
        selector.linkChanged(11, FAMILY_IPV4 or FAMILY_IPV6)
        selector.linkChanged(22, FAMILY_IPV4)
        val selected = selector.choosePhysicalNetwork(22) { error("Unexpected link read") }
        assertEquals(PhysicalNetworkSelection(22L, FAMILY_IPV4, FAMILY_IPV4), selected)
    }

    @Test
    fun generationHistoryKeepsOnlyCurrentAndAdjacentPrevious() {
        val history = GenerationNetworkHistory<String>()
        history.record(0, "G0")
        history.record(1, "G1")
        assertEquals("G0", history.get(0))
        assertEquals("G1", history.get(1))

        history.record(2, "G2")
        assertNull(history.get(0))
        assertEquals(listOf(2L, 1L), history.retainedGenerations())

        history.clear()
        assertTrue(history.retainedGenerations().isEmpty())
    }

    @Test
    fun absentNetworkStillConsumesItsGenerationSlot() {
        val history = GenerationNetworkHistory<String>()
        history.record(0, "G0")
        history.record(1, null)
        history.record(2, "G2")
        assertNull(history.get(0))
        assertNull(history.get(1))
        assertEquals("G2", history.get(2))
        assertEquals(listOf(2L, 1L), history.retainedGenerations())
    }

    @Test
    fun lateHistoryRecordCannotRestoreAnExpiredGeneration() {
        val history = GenerationNetworkHistory<String>()
        history.record(2, "G2")
        history.record(1, "G1")
        history.record(0, "G0")
        assertEquals(listOf(2L, 1L), history.retainedGenerations())
        assertNull(history.get(0))
    }
}
