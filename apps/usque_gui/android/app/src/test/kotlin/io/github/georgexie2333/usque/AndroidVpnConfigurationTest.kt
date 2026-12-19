package io.github.georgexie2333.usque

import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.Inet4Address
import java.net.Inet6Address
import java.net.InetAddress

class AndroidVpnConfigurationTest {
    @Test
    fun privateRoutesKeepLanInsideVpnUntilCleared() {
        val source = jsonProfile().put("allow_lan", true)
        assertTrue(AndroidVpnProfile.parse(source.toString()).allowLan)
        source.put("private_network", "10.20.0.0/16\nhome.arpa 10.20.0.53")
        val profile = AndroidVpnProfile.parse(source.toString())
        assertTrue(!profile.allowLan)
        assertTrue(profile.splitDnsEnabled)
        source.put("private_network", "")
        assertTrue(AndroidVpnProfile.parse(source.toString()).allowLan)
    }

    @Test
    fun adsToggleKeepsTunIdentityAndPhysicalDnsRequirements() {
        val before = AndroidVpnProfile.parse(jsonProfile().toString())
        val after =
            AndroidVpnProfile.parse(
                jsonProfile().put("routing", JSONObject().put("ads_enabled", true)).toString(),
            )
        assertTrue(before.splitDnsEnabled)
        assertTrue(after.splitDnsEnabled)
        assertTrue(TunIdentity.from(before).sameForReuse(TunIdentity.from(after)))
        assertEquals(before.requiresPhysicalDns, after.requiresPhysicalDns)
    }

    @Test
    fun rejectAndAdsNeedSyntheticDnsButNotPhysicalDns() {
        for (action in listOf("reject", "proxy", "direct")) {
            val routing =
                JSONObject().put(
                    "rules",
                    JSONArray().put(JSONObject().put("kind", "domain").put("action", action)),
                )
            val profile = AndroidVpnProfile.parse(jsonProfile().put("routing", routing).toString())
            assertTrue(profile.splitDnsEnabled)
            assertEquals(action == "direct", profile.requiresPhysicalDns)
        }
        val ads =
            AndroidVpnProfile.parse(
                jsonProfile().put("routing", JSONObject().put("ads_enabled", true)).toString(),
            )
        assertTrue(ads.splitDnsEnabled)
        assertEquals(false, ads.requiresPhysicalDns)
        assertThrows(IllegalArgumentException::class.java) {
            ApplicationRoutingFields.parse(
                JSONObject().put(
                    "routing",
                    JSONObject().put(
                        "rules",
                        JSONArray().put(JSONObject().put("kind", "domain").put("action", "unknown")),
                    ),
                ),
            )
        }
    }

    @Test
    fun encryptedWarpDnsCapturesWithoutBypassesAndChangesTunIdentity() {
        val plain = AndroidVpnProfile.parse(jsonProfile().toString())
        for (dataPlane in listOf("connect_ip", "l4_proxy")) {
            for (mode in listOf("doh", "dot")) {
                val encrypted =
                    AndroidVpnProfile.parse(
                        jsonProfile()
                            .put("data_plane", dataPlane)
                            .put("warp_dns", JSONObject().put("mode", mode))
                            .toString(),
                    )
                assertTrue(encrypted.splitDnsEnabled)
                assertEquals(false, encrypted.requiresPhysicalDns)
                assertEquals(mode, encrypted.warpDnsMode)
                assertTrue(!TunIdentity.from(plain).sameForReuse(TunIdentity.from(encrypted)))
                assertTrue(
                    !TunIdentity.from(encrypted).sameForReuse(TunIdentity.from(encrypted.copy(warpDnsMode = "plain"))),
                )
                assertEquals(
                    true,
                    encrypted.copy(vpnGateEnabled = true, dnsMode = "localConfigured").splitDnsEnabled,
                )
            }
        }
    }

    @Test
    fun encryptedWarpDnsRetainsDormantPlainAddressesWithoutUsingTheirRouteChecks() {
        for (address in listOf("162.159.198.2", "10.0.0.1")) {
            val source =
                jsonProfile()
                    .put("allow_lan", true)
                    .put("dns_v4", address)
                    .put("warp_dns", JSONObject().put("mode", "doh"))
            assertEquals(address, AndroidVpnProfile.parse(source.toString()).dnsIpv4.hostAddress)
            source.put("warp_dns", JSONObject().put("mode", "plain"))
            assertThrows(IllegalArgumentException::class.java) { AndroidVpnProfile.parse(source.toString()) }
        }
        val malformed =
            jsonProfile()
                .put("dns_v4", "dns.example")
                .put("warp_dns", JSONObject().put("mode", "dot"))
        assertThrows(IllegalArgumentException::class.java) { AndroidVpnProfile.parse(malformed.toString()) }
        for (address in listOf("0.0.0.0", "127.0.0.1", "224.0.0.1")) {
            val invalid =
                jsonProfile()
                    .put("dns_v4", address)
                    .put("warp_dns", JSONObject().put("mode", "dot"))
            assertThrows(IllegalArgumentException::class.java) { AndroidVpnProfile.parse(invalid.toString()) }
        }
        val unknown = jsonProfile().put("warp_dns", JSONObject().put("mode", "future"))
        assertThrows(IllegalArgumentException::class.java) { AndroidVpnProfile.parse(unknown.toString()) }
    }

    @Test
    fun onlyEnabledHttpAndSocksChainsCaptureBeforeWaitingForTheNetwork() {
        for (source in listOf("http_proxy", "socks5_proxy", "wireguard_custom", "openvpn_custom", "vpn_gate")) {
            for (enabled in listOf(false, true)) {
                val json =
                    jsonProfile()
                        .put("chain_exit", JSONObject().put("enabled", enabled).put("source", source))
                        .put("vpn_gate", JSONObject().put("enabled", true))
                val profile = AndroidVpnProfile.parse(json.toString())
                assertEquals(enabled && source in setOf("http_proxy", "socks5_proxy"), profile.proxyChainEnabled)
                assertEquals(enabled, profile.vpnGateEnabled)
            }
        }
        assertEquals(false, AndroidVpnProfile.parse(jsonProfile().toString()).proxyChainEnabled)
    }

    @Test
    fun presetsValidateRegionAndPolicyWithoutUsingDormantManualIpv6() {
        val source =
            jsonProfile()
                .put("endpoint_selection", "custom")
                .put("ip_policy", "ipv6Only")
                .put("endpoint_v6", "2606:4700:4700::1111")
        for (region in listOf("us", "de", "fi", "nl", "gb", "my")) {
            AndroidVpnProfile.parse(source.put("endpoint_preset_region", region).toString())
        }
        source.put("ip_policy", "automatic")
        assertThrows(IllegalArgumentException::class.java) { AndroidVpnProfile.parse(source.toString()) }
        source.put("ip_policy", "preferIpv6").put("endpoint_preset_region", "invalid")
        assertThrows(IllegalArgumentException::class.java) { AndroidVpnProfile.parse(source.toString()) }
        source.put("endpoint_preset_region", "fi").put("endpoint_v4", "1.1.1.1")
        assertThrows(IllegalArgumentException::class.java) { AndroidVpnProfile.parse(source.toString()) }
    }

    @Test
    fun automaticIgnoresDormantCustomDnsClashesButLegacyCustomRemainsStrict() {
        val source = jsonProfile().put("endpoint_v4", "1.1.1.1")
        assertThrows(IllegalArgumentException::class.java) { AndroidVpnProfile.parse(source.toString()) }
        source.put("endpoint_selection", "custom")
        assertThrows(IllegalArgumentException::class.java) { AndroidVpnProfile.parse(source.toString()) }
        source.put("endpoint_selection", "automatic")
        assertEquals("1.1.1.1", AndroidVpnProfile.parse(source.toString()).dnsIpv4.hostAddress)
        source.put("endpoint_selection", "unknown")
        assertThrows(IllegalArgumentException::class.java) { AndroidVpnProfile.parse(source.toString()) }
    }

    @Test
    fun automaticIgnoresDormantAddressesInOrganisationRanges() {
        val source =
            jsonProfile()
                .put("endpoint_selection", "automatic")
                .put("endpoint_v4", "162.159.197.2")
                .put("dns_v4", "162.159.197.2")
        assertEquals("162.159.197.2", AndroidVpnProfile.parse(source.toString()).dnsIpv4.hostAddress)
        source
            .put("endpoint_v4", "162.159.198.2")
            .put("dns_v4", "1.1.1.1")
            .put("endpoint_v6", "2606:4700:102::2")
            .put("dns_v6", "2606:4700:102::2")
        assertEquals(
            InetAddress.getByName("2606:4700:102::2"),
            AndroidVpnProfile.parse(source.toString()).dnsIpv6,
        )
        source.put("endpoint_selection", "custom")
        assertThrows(IllegalArgumentException::class.java) { AndroidVpnProfile.parse(source.toString()) }
    }

    @Test
    fun customAcceptsAddressesWithoutAnEndpointPoolRestriction() {
        for ((ipv4, ipv6) in listOf(
            "162.159.197.2" to "2606:4700:102::2",
            "192.0.2.45" to "2001:db8::45",
            "10.20.30.40" to "fd00::40",
        )) {
            val source =
                jsonProfile()
                    .put("endpoint_selection", "custom")
                    .put("endpoint_v4", ipv4)
                    .put("endpoint_v6", ipv6)
            assertEquals(source.getString("id"), AndroidVpnProfile.parse(source.toString()).id)
        }
    }

    @Test
    fun customDomainsAcceptDnsLengthBoundariesWithoutTheCidrLimit() {
        for (length in listOf(128, 129, 253)) {
            val domain = domainOfLength(length)
            val source = jsonProfile().put("bypass_domains", JSONArray().put(domain))
            assertEquals(listOf(domain), AndroidVpnProfile.parse(source.toString()).bypassDomains)
        }
        val source = jsonProfile().put("bypass_domains", JSONArray().put(domainOfLength(254)))
        val error = assertThrows(IllegalArgumentException::class.java) { AndroidVpnProfile.parse(source.toString()) }
        assertEquals("Invalid bypass domain", error.message)
    }

    @Test
    fun customDomainsKeepTrailingDotsAndUnicodeForCoreNormalization() {
        val supplementary = List(4) { "\uD840\uDC00".repeat(32) }.joinToString(".")
        assertTrue(supplementary.length > 253)
        for (domain in listOf(domainOfLength(253) + ".", "BÜCHER.example.", "xn--bcher-kva.example", supplementary)) {
            val source = jsonProfile().put("bypass_domains", JSONArray().put(" $domain "))
            assertEquals(listOf(domain), AndroidVpnProfile.parse(source.toString()).bypassDomains)
        }
    }

    @Test
    fun absentNullAndEmptyCustomDomainsKeepLiveAdsDnsReady() {
        for (source in listOf(
            jsonProfile(),
            jsonProfile().put("bypass_domains", JSONObject.NULL),
            jsonProfile().put("bypass_domains", JSONArray()),
        )) {
            val profile = AndroidVpnProfile.parse(source.toString())
            assertTrue(profile.bypassDomains.isEmpty())
            assertTrue(profile.splitDnsEnabled)
            assertEquals(false, profile.requiresPhysicalDns)
        }
    }

    @Test
    fun emptyAndNullCustomDomainEntriesAreRejected() {
        for (domain in listOf("", " \t ", ".")) {
            val source = jsonProfile().put("bypass_domains", JSONArray().put(domain))
            val error =
                assertThrows(IllegalArgumentException::class.java) { AndroidVpnProfile.parse(source.toString()) }
            assertEquals("Invalid bypass domain", error.message)
        }
        val source = jsonProfile().put("bypass_domains", JSONArray().put(JSONObject.NULL))
        assertThrows(JSONException::class.java) { AndroidVpnProfile.parse(source.toString()) }
    }

    @Test
    fun customDomainLengthDoesNotRelaxBypassCidrParsing() {
        val cidrs = listOf("192.0.2.0/24", "2001:db8::/32")
        val source =
            jsonProfile()
                .put("bypass_domains", JSONArray().put(domainOfLength(253)))
                .put("bypass_cidrs", JSONArray(cidrs))
        assertEquals(cidrs, AndroidVpnProfile.parse(source.toString()).bypassCidrs)
        source.put("bypass_cidrs", JSONArray().put("a".repeat(129)))
        val error = assertThrows(IllegalArgumentException::class.java) { AndroidVpnProfile.parse(source.toString()) }
        assertEquals("Invalid bypass CIDR", error.message)
    }

    @Test
    fun customDomainsReusePreparedDnsWithoutChangingTunIdentity() {
        val before = AndroidVpnProfile.parse(jsonProfile().toString())
        val after =
            AndroidVpnProfile.parse(
                jsonProfile().put("bypass_domains", JSONArray().put(domainOfLength(253))).toString(),
            )
        assertTrue(after.geoDirectCountries.isEmpty())
        assertTrue(after.splitDnsEnabled)
        assertTrue(after.requiresPhysicalDns)
        for (mode in listOf("doh", "dot")) {
            assertEquals(false, after.copy(directDnsMode = mode).requiresPhysicalDns)
        }
        assertTrue(TunIdentity.from(before).sameForReuse(TunIdentity.from(after)))
        val shorter = after.copy(bypassDomains = listOf("example.com"))
        assertTrue(TunIdentity.from(shorter).sameForReuse(TunIdentity.from(after)))
    }

    @Test
    fun customExitKeepsSyntheticDnsEvenWithoutUsableUpstreams() {
        val configured = profile("automatic").copy(vpnGateEnabled = true, customChain = true, dnsMode = "system")
        assertTrue(configured.splitDnsEnabled)
        val network =
            VpnGateNetwork.parse(
                JSONObject()
                    .put(
                        "ipv4",
                        "10.8.0.2",
                    ).put("ipv6", JSONObject.NULL)
                    .put("mtu", 1280)
                    .put("dns_servers", JSONArray()),
            )
        assertTrue(network.dns.isEmpty())
        assertTrue(configured.dnsServers.isNotEmpty())
    }

    @Test
    fun gateRemoteDnsUsesInternalRoutesAndPreservesExplicitLocalDns() {
        val gate = profile("automatic").copy(vpnGateEnabled = true, allowLan = true)
        assertTrue(gate.splitDnsEnabled)
        assertEquals(false, gate.requiresPhysicalDns)
        assertTrue(gate.copy(dnsMode = "localConfigured").splitDnsEnabled)
        assertTrue(gate.copy(dnsMode = "localConfigured", geoDirectCountries = listOf("CN")).splitDnsEnabled)
    }

    @Test
    fun l4AlwaysAddsInternalDnsWithoutRequiringPhysicalDnsOrGeo() {
        val l4 = profile("ipv4Only").copy(dataPlane = "l4_proxy")
        assertTrue(l4.splitDnsEnabled)
        assertEquals(false, l4.requiresPhysicalDns)
        assertEquals(listOf(l4.dnsIpv4, l4.dnsIpv6), l4.dnsServers)
    }

    @Test
    fun encryptedBootstrapDoesNotRequirePhysicalDnsMetadata() {
        val geo = profile("automatic").copy(geoDirectCountries = listOf("CN"))
        assertTrue(geo.requiresPhysicalDns)
        for (mode in listOf("doh", "dot")) {
            assertEquals(false, geo.copy(directDnsMode = mode).requiresPhysicalDns)
            assertTrue(geo.copy(directDnsMode = mode).splitDnsEnabled)
        }
        assertEquals(false, profile("automatic").requiresPhysicalDns)
    }

    @Test
    fun ipv4OnlyEndpointPolicyStillBuildsADualStackTunnel() {
        val profile = profile("ipv4Only")

        assertEquals(listOf(profile.dnsIpv4, profile.dnsIpv6), profile.dnsServers)
    }

    @Test
    fun ipv6OnlyEndpointPolicyStillBuildsADualStackTunnel() {
        val profile = profile("ipv6Only")

        assertEquals(listOf(profile.dnsIpv4, profile.dnsIpv6), profile.dnsServers)
    }

    @Test
    fun geoCountriesEnableSplitDnsWithoutReplacingWarpUpstreams() {
        val profile = profile("auto").copy(geoDirectCountries = listOf("CN"))

        assertTrue(profile.splitDnsEnabled)
        assertEquals(listOf(profile.dnsIpv4, profile.dnsIpv6), profile.dnsServers)
    }

    private fun domainOfLength(length: Int): String {
        val labels = mutableListOf<String>()
        var remaining = length
        while (remaining > 63) {
            val labelLength = minOf(63, remaining - 2)
            labels += "a".repeat(labelLength)
            remaining -= labelLength + 1
        }
        labels += "a".repeat(remaining)
        return labels.joinToString(".")
    }

    private fun jsonProfile(): JSONObject =
        JSONObject()
            .put("id", "11111111-2222-4333-8444-555555555555")
            .put("name", "Endpoint policy test")
            .put("mode", "vpn")
            .put("ip_policy", "automatic")
            .put("mtu", 1280)
            .put("dns_mode", "tunnel")
            .put("dns_v4", "1.1.1.1")
            .put("dns_v6", "2606:4700:4700::1111")
            .put("endpoint_v4", "162.159.198.2")
            .put("endpoint_v6", "2606:4700:103::2")
            .put("kill_switch", true)
            .put("allow_lan", false)
            .put("bypass_cidrs", JSONArray())

    private fun profile(ipPolicy: String): AndroidVpnProfile =
        AndroidVpnProfile(
            id = "11111111-2222-4333-8444-555555555555",
            name = "Endpoint policy test",
            ipPolicy = ipPolicy,
            mtu = 1280,
            dnsMode = "tunnel",
            dnsIpv4 = InetAddress.getByName("1.1.1.1") as Inet4Address,
            dnsIpv6 = InetAddress.getByName("2606:4700:4700::1111") as Inet6Address,
            killSwitch = true,
            allowLan = false,
            bypassCidrs = emptyList(),
        )
}
