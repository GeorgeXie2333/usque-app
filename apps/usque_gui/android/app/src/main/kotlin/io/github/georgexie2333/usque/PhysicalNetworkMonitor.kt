package io.github.georgexie2333.usque

import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.os.Build
import android.os.Handler
import java.net.Inet4Address
import java.net.Inet6Address
import java.net.InetAddress
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference

internal const val FAMILY_IPV4 = 0x1
internal const val FAMILY_IPV6 = 0x2

/** An immutable reconnect hint; it never grants permission to bind a socket. */
internal data class RecoveryNetworkSnapshot(
    val generation: Long = 0L,
    val known: Boolean = false,
    val familyMask: Int = 0,
) {
    fun toWire(): LongArray = longArrayOf(generation, if (known) 1L else 0L, familyMask.toLong())
}

internal fun publishRecoveryNetworkSnapshot(
    state: AtomicReference<RecoveryNetworkSnapshot>,
    next: RecoveryNetworkSnapshot,
): Boolean {
    while (true) {
        val previous = state.get()
        if (next.generation < previous.generation || next == previous) return false
        if (state.compareAndSet(previous, next)) return true
    }
}

/**
 * Tracks non-VPN physical networks, schedules reselection, and owns the underlying-network
 * generation counter used by the Rust engine. [PhysicalNetworkSelector] ranks candidates.
 */
internal class PhysicalNetworkMonitor(
    private val mainHandler: Handler,
    private val listener: Listener,
    private val selectionDelayMillis: Long = 100L,
) {
    interface Listener {
        /**
         * Reports the first observation and changes in network, family or scoped DNS.
         */
        fun onUnderlyingNetworkChanged(
            selectedNetwork: Network?,
            selectedFamilyMask: Int,
            generation: Long,
        )
    }

    private val selector = PhysicalNetworkSelector<Network, LinkProperties>({ it.networkHandle }, ::familyMask)
    private val underlyingNetwork = AtomicReference<Network?>(null)
    private val underlyingFamilyMask = AtomicInteger()

    @Volatile
    private var regionIpv6Available = false
    private val underlyingDnsServers = AtomicReference<List<InetAddress>>(emptyList())
    private val networkRestartGeneration = NetworkRestartGeneration()
    private val recoverySnapshot = AtomicReference(RecoveryNetworkSnapshot())
    private val generationNetworks = GenerationNetworkHistory<Network>()
    private val networkSelectionTask = Runnable(::selectUnderlyingNetwork)
    private var connectivity: ConnectivityManager? = null
    private val periodicSelection =
        object : Runnable {
            override fun run() {
                val manager = connectivity ?: return
                refreshCandidates(manager)
                selectUnderlyingNetwork()
                if (connectivity != null) mainHandler.postDelayed(this, 1_000L)
            }
        }

    // Enumeration recovers missed callbacks, including a network that appeared
    // while the service was suspended. Exact-generation binding still checks it.
    @Suppress("DEPRECATION")
    private fun refreshCandidates(manager: ConnectivityManager) {
        selector.refresh(
            discover = { manager.allNetworks.toSet() },
            score = { networkScore(manager.getNetworkCapabilities(it)) },
        )
    }

    private val networkCallback =
        object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                updateCandidates { selector.available(network) }
            }

            override fun onCapabilitiesChanged(
                network: Network,
                networkCapabilities: NetworkCapabilities,
            ) {
                updateCandidates { selector.capabilitiesChanged(network, networkScore(networkCapabilities)) }
            }

            override fun onLinkPropertiesChanged(
                network: Network,
                linkProperties: LinkProperties,
            ) {
                updateCandidates { selector.linkChanged(network, linkProperties) }
            }

            override fun onBlockedStatusChanged(
                network: Network,
                blocked: Boolean,
            ) {
                updateCandidates { selector.blockedChanged(network, blocked) }
            }

            override fun onLost(network: Network) {
                updateCandidates { selector.lost(network) }
            }
        }

    fun register(connectivityManager: ConnectivityManager) {
        val request =
            NetworkRequest
                .Builder()
                .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
                .addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
                .build()
        // Serialize callback updates with polling so an in-flight link read
        // cannot overwrite a newer callback or resurrect a lost network.
        connectivityManager.registerNetworkCallback(request, networkCallback, mainHandler)
        connectivity = connectivityManager
        mainHandler.removeCallbacks(periodicSelection)
        mainHandler.post(periodicSelection)
    }

    fun unregister(connectivityManager: ConnectivityManager) {
        connectivity = null
        mainHandler.removeCallbacks(periodicSelection)
        mainHandler.removeCallbacks(networkSelectionTask)
        try {
            connectivityManager.unregisterNetworkCallback(networkCallback)
        } catch (_: IllegalArgumentException) {
            // The callback may already have been revoked while the process exited.
        }
        selector.clear()
        regionIpv6Available = false
        generationNetworks.clear()
        recoverySnapshot.set(RecoveryNetworkSnapshot(generation = generation()))
    }

    fun underlyingNetwork(): Network? = underlyingNetwork.get()

    fun underlyingFamilyMask(): Int = underlyingFamilyMask.get()

    fun hasRegionIpv6(): Boolean = regionIpv6Available

    fun underlyingDnsServers(): List<InetAddress> = underlyingDnsServers.get()

    fun generation(): Long = networkRestartGeneration.get()

    fun recoverySnapshot(): LongArray = recoverySnapshot.get().toWire()

    fun bumpGeneration(): Long {
        val generation = networkRestartGeneration.bump()
        generationNetworks.record(generation, underlyingNetwork.get())
        recoverySnapshot.updateAndGet { previous -> previous.copy(generation = maxOf(generation, previous.generation)) }
        return generation
    }

    fun networkForGeneration(generation: Long): Network? = generationNetworks.get(generation)

    private inline fun updateCandidates(update: () -> Unit) {
        if (connectivity == null) return
        update()
        mainHandler.removeCallbacks(networkSelectionTask)
        mainHandler.postDelayed(networkSelectionTask, selectionDelayMillis)
    }

    fun cancelScheduledSelection() {
        mainHandler.removeCallbacks(networkSelectionTask)
    }

    /**
     * Blocks until a usable underlying network is selected or [waitMillis] elapses.
     * Returns false if [isCurrent] becomes false while waiting.
     */
    fun awaitPhysicalNetwork(
        isCurrent: () -> Boolean,
        waitMillis: Long,
        requireDns: Boolean = false,
    ): Boolean {
        val deadline = System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(waitMillis)
        while (System.nanoTime() < deadline) {
            if (!isCurrent()) return false
            if (
                underlyingNetwork.get() != null &&
                (!requireDns || underlyingDnsServers.get().isNotEmpty())
            ) {
                return true
            }
            try {
                Thread.sleep(50)
            } catch (_: InterruptedException) {
                Thread.currentThread().interrupt()
                return false
            }
        }
        return underlyingNetwork.get() != null &&
            (!requireDns || underlyingDnsServers.get().isNotEmpty()) &&
            isCurrent()
    }

    private fun selectUnderlyingNetwork() {
        val manager = connectivity ?: return
        val selection =
            selector.choosePhysicalNetwork(
                currentHandle = underlyingNetwork.get()?.networkHandle,
                readLink = manager::getLinkProperties,
            )
        val selectedNetwork = selection?.network
        val selectedFamilyMask = selection?.familyMask ?: 0
        regionIpv6Available =
            usableRegionIpv6(selectedFamilyMask, selection?.linkProperties?.linkAddresses?.map { it.address })
        val selectedDnsServers =
            selection
                ?.linkProperties
                ?.dnsServers
                ?.distinctBy(::dnsServerKey)
                ?.sortedBy(::dnsServerKey)
                ?.take(8)
                ?: emptyList()
        val previousNetwork = underlyingNetwork.getAndSet(selectedNetwork)
        val previousFamilyMask = underlyingFamilyMask.getAndSet(selectedFamilyMask)
        val previousDnsServers = underlyingDnsServers.getAndSet(selectedDnsServers)
        val changedGeneration =
            networkRestartGeneration.bumpIfChanged(
                hasUnderlyingSelectionChanged(
                    previousHandle = previousNetwork?.networkHandle,
                    previousFamilyMask = previousFamilyMask,
                    selectedHandle = selectedNetwork?.networkHandle,
                    selectedFamilyMask = selectedFamilyMask,
                    previousDnsServers = previousDnsServers.map(::dnsServerKey),
                    selectedDnsServers = selectedDnsServers.map(::dnsServerKey),
                ),
            )
        val generation = changedGeneration ?: generation()
        val nextSnapshot = RecoveryNetworkSnapshot(generation, true, selectedFamilyMask)
        val snapshotChanged = publishRecoveryNetworkSnapshot(recoverySnapshot, nextSnapshot)
        generationNetworks.record(generation, selectedNetwork)
        if (changedGeneration != null || snapshotChanged) {
            listener.onUnderlyingNetworkChanged(selectedNetwork, selectedFamilyMask, generation)
        }
    }
}

/**
 * Returns true when the selected network, address-family mask or scoped DNS changed.
 * Used by the monitor and covered by unit tests for generation bump conditions.
 */
internal fun hasUnderlyingSelectionChanged(
    previousHandle: Long?,
    previousFamilyMask: Int,
    selectedHandle: Long?,
    selectedFamilyMask: Int,
    previousDnsServers: List<String> = emptyList(),
    selectedDnsServers: List<String> = emptyList(),
): Boolean =
    previousHandle != selectedHandle ||
        previousFamilyMask != selectedFamilyMask ||
        previousDnsServers != selectedDnsServers

private fun dnsServerKey(address: InetAddress): String =
    when (address) {
        is Inet6Address -> "${address.hostAddress?.substringBefore('%')}|${address.scopeId}"
        else -> "${address.hostAddress}|0"
    }

// Ordinary endpoint discovery can try both families when Android has not
// reported link properties yet. A Smart preset needs a confirmed IPv6 path.
internal fun usableRegionIpv6(
    mask: Int,
    addresses: List<InetAddress>?,
): Boolean =
    mask and FAMILY_IPV6 != 0 &&
        addresses?.any {
            it is Inet6Address && !it.isAnyLocalAddress && !it.isLinkLocalAddress &&
                !it.isLoopbackAddress && !it.isMulticastAddress && !it.isSiteLocalAddress
        } == true

internal fun familyMask(linkProperties: LinkProperties?): Int {
    if (linkProperties == null) return FAMILY_IPV4 or FAMILY_IPV6
    var mask = 0
    for (route in linkProperties.routes) {
        if (!route.isDefaultRoute) continue
        when (route.destination.address) {
            is Inet4Address -> mask = mask or FAMILY_IPV4
            is Inet6Address -> mask = mask or FAMILY_IPV6
        }
    }
    return internetFamilyMask(mask, linkProperties.linkAddresses.map { it.address })
}

// A router advertisement can give an IPv4 uplink an IPv6 default route
// with only link/site-local sources. Public DIRECT destinations cannot use
// those sources. Keep unknown links and IPv6-only discovery unchanged.
internal fun internetFamilyMask(
    routes: Int,
    addresses: List<InetAddress>,
): Int =
    if (routes == (FAMILY_IPV4 or FAMILY_IPV6) &&
        addresses.any { it is Inet4Address } && !usableRegionIpv6(routes, addresses)
    ) {
        FAMILY_IPV4
    } else {
        routes
    }

// allNetworks can include a validated standby cellular network that ordinary
// apps cannot bind yet. FOREGROUND describes the network, even with the screen
// off. The service does not request CHANGE_NETWORK_STATE to use standby paths.
internal inline fun isPhysicalNetworkEligible(
    foreground: Boolean?,
    hasCapability: (Int) -> Boolean,
): Boolean =
    foreground != false &&
        hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) &&
        hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN) &&
        hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_RESTRICTED)

internal fun networkScore(capabilities: NetworkCapabilities?): Int? {
    if (capabilities == null) return null
    val foreground =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_FOREGROUND)
        } else {
            null
        }
    if (!isPhysicalNetworkEligible(foreground, capabilities::hasCapability)) return null
    var score =
        if (capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED)) {
            100
        } else {
            0
        }
    score +=
        when {
            capabilities.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) -> 40
            capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> 30
            capabilities.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> 20
            else -> 10
        }
    return score
}

/**
 * Generation counter used when disconnect/clear paths force a transport rebuild
 * independent of ConnectivityManager callbacks. Covered by unit tests.
 */
internal class NetworkRestartGeneration(
    initial: Long = 0L,
) {
    private val value = AtomicLong(initial)

    fun get(): Long = value.get()

    fun bump(): Long = value.incrementAndGet()

    /**
     * Bumps and returns the new generation only when [changed] is true; otherwise null.
     */
    fun bumpIfChanged(changed: Boolean): Long? = if (changed) bump() else null
}

/** Keeps only the exact current and immediately previous generation binding. */
internal class GenerationNetworkHistory<T> {
    private val entries = ArrayDeque<Pair<Long, T?>>(2)

    @Synchronized
    fun record(
        generation: Long,
        value: T?,
    ) {
        val newest = maxOf(generation, entries.firstOrNull()?.first ?: generation)
        entries.removeAll { it.first == generation || it.first < newest - 1 }
        if (generation < newest - 1) return
        if (generation == newest) {
            entries.addFirst(generation to value)
        } else {
            entries.addLast(generation to value)
        }
        while (entries.size > 2) {
            entries.removeLast()
        }
    }

    @Synchronized
    fun get(generation: Long): T? = entries.firstOrNull { it.first == generation }?.second

    @Synchronized
    fun clear() {
        entries.clear()
    }

    @Synchronized
    internal fun retainedGenerations(): List<Long> = entries.map { it.first }
}
