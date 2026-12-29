package io.github.georgexie2333.usque

import android.net.ConnectivityManager
import android.net.DnsResolver
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Build
import android.os.CancellationSignal
import android.os.Handler
import android.os.Process
import androidx.annotation.RequiresApi
import java.net.InetAddress
import java.util.concurrent.Executor

/** Checks Android's resolver independently from the remote WARP resolver.
 * Never resolve on a default or physical network. Only a VPN owned by this
 * process's UID, with our own split-DNS addresses, is eligible.
 */
internal class RegionSystemDns(
    private val handler: Handler,
    private val worker: Executor,
    private val splitDns: Set<InetAddress>,
) {
    data class Session(
        val generation: Long,
        val network: Long,
        val reconnects: Int,
        val deadline: Long,
    )

    private var session: Session? = null
    private var sequence = 0L
    private var signal: CancellationSignal? = null
    private var pending: Runnable? = null

    fun cancel() {
        sequence++
        session = null
        pending?.let(handler::removeCallbacks)
        pending = null
        signal?.cancel()
        signal = null
    }

    @RequiresApi(Build.VERSION_CODES.R)
    private fun ownedVpn(manager: ConnectivityManager): Network? {
        val network = manager.activeNetwork ?: return null
        val caps = manager.getNetworkCapabilities(network) ?: return null
        if (!caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN) || caps.ownerUid != Process.myUid()) return null
        val properties = manager.getLinkProperties(network) ?: return null
        val servers = properties.dnsServers
        if (properties.isPrivateDnsActive || servers.isEmpty() || servers.any { it !in splitDns }) return null
        return network
    }

    @RequiresApi(Build.VERSION_CODES.R)
    fun observe(
        key: Session,
        profile: String,
        manager: ConnectivityManager,
        current: () -> Boolean,
        publish: (String) -> Unit,
    ) {
        if (session == key) return
        cancel()
        session = key
        val revision = sequence
        publish("")
        worker.execute {
            val parsed = runCatching { AndroidVpnProfile.parse(profile) }.getOrNull() ?: return@execute
            if (parsed.bypassDomains.isNotEmpty() || parsed.geoDirectCountries.isNotEmpty() ||
                parsed.routingDomainRules || parsed.routingDirectDomains || parsed.proxyChainEnabled
            ) {
                return@execute
            }
            handler.post {
                if (revision != sequence || !current()) return@post
                val vpn = runCatching { ownedVpn(manager) }.getOrNull() ?: return@post

                fun valid() = revision == sequence && current() && runCatching { ownedVpn(manager) }.getOrNull() == vpn

                query(vpn, 0, ::valid, publish)
            }
        }
    }

    @RequiresApi(Build.VERSION_CODES.R)
    private fun query(
        vpn: Network,
        attempt: Int,
        valid: () -> Boolean,
        publish: (String) -> Unit,
    ) {
        if (!valid()) return
        val request = CancellationSignal()
        signal = request

        fun complete(ok: Boolean) {
            if (signal !== request) return
            signal = null
            pending?.let(handler::removeCallbacks)
            pending = null
            request.cancel()
            if (!valid()) return
            publish(if (ok) "ok" else "failed")
            if (!ok && attempt < 2) {
                val next = Runnable { query(vpn, attempt + 1, valid, publish) }
                pending = next
                handler.postDelayed(next, if (attempt == 0) 1000L else 3000L)
            }
        }

        val timeout = Runnable { complete(false) }
        pending = timeout
        handler.postDelayed(timeout, 3000L)
        try {
            DnsResolver.getInstance().query(
                vpn,
                "www.cloudflare.com",
                DnsResolver.FLAG_NO_CACHE_LOOKUP,
                { handler.post(it) },
                request,
                object : DnsResolver.Callback<List<InetAddress>> {
                    override fun onAnswer(
                        answer: List<InetAddress>,
                        rcode: Int,
                    ) = complete(rcode == 0 && answer.isNotEmpty())

                    override fun onError(error: DnsResolver.DnsException) = complete(false)
                },
            )
        } catch (_: RuntimeException) {
            complete(false)
        }
    }
}
