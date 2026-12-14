//! Transient source labels on the existing Wintun. They are host addresses,
//! not gateways. Never change a default route, DNS, MTU or interface metric.

use super::*;
use usque_platform::app_ingress::{SourceLabels, SourcePair};

#[cfg(test)]
mod tests;

pub(in crate::windows) struct SourceInstallation {
    adapter: MutationReceipt,
    luid: u64,
    index: u32,
    labels: SourceLabels,
    owned: Vec<IpAddr>,
}

/// IP Helper may deliver additions for our own host addresses seconds after
/// CreateUnicastIpAddressEntry returns. Only one exact addition per planned
/// address can be consumed. Neither deletion nor a duplicate is expected.
pub(in crate::windows) struct ExpectedRoutes {
    luid: u64,
    index: u32,
    labels: SourceLabels,
    seen: std::sync::atomic::AtomicU32,
}

impl ExpectedRoutes {
    pub(in crate::windows) fn new(luid: u64, index: u32, labels: SourceLabels) -> Self {
        Self {
            luid,
            index,
            labels,
            seen: std::sync::atomic::AtomicU32::new(0),
        }
    }

    pub(in crate::windows) fn consume_addition(
        &self,
        interface: NET_LUID_LH,
        index: u32,
        destination: &IP_ADDRESS_PREFIX,
        next: &SOCKADDR_INET,
    ) -> bool {
        if self.luid == 0
            || self.index == 0
            || luid_value(interface) != self.luid
            || self.index != index
        {
            return false;
        }
        let Ok((address, 0)) = ip_from_sockaddr(&destination.Prefix) else {
            return false;
        };
        let host = host_network(address);
        if destination.PrefixLength != host.prefix_len()
            || !matches!(ip_from_sockaddr(next),Ok((hop,0)) if hop==unspecified(host))
        {
            return false;
        }
        let Some(i) = addresses(self.labels).position(|ip| ip == address) else {
            return false;
        };
        let Some(mask) = 1u32.checked_shl(i as u32) else {
            return false;
        };
        self.seen
            .fetch_or(mask, std::sync::atomic::Ordering::AcqRel)
            & mask
            == 0
    }
}

impl SourceInstallation {
    pub(in crate::windows) fn expected_routes(&self) -> ExpectedRoutes {
        ExpectedRoutes::new(self.luid, self.index, self.labels)
    }

    /// A new service instance has lost its kernel session and all file
    /// handles. A journal entry alone cannot authorize deleting a row.
    pub(in crate::windows) fn absent(
        adapter: &MutationReceipt,
        labels: SourceLabels,
    ) -> Result<bool, NetworkError> {
        let MutationReceipt::WintunAdapter { interface_luid, .. } = adapter else {
            return Err(NetworkError::AdapterIdentity);
        };
        if !inspect_adapter_identity(adapter)? {
            return Ok(true);
        }
        for ip in addresses(labels) {
            if address_exists(*interface_luid, ip)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(in crate::windows) fn plan(
        adapter: &MutationReceipt,
        labels: SourceLabels,
    ) -> Result<Self, NetworkError> {
        let MutationReceipt::WintunAdapter {
            interface_luid: luid,
            adapter_guid,
            ..
        } = adapter
        else {
            return Err(NetworkError::AdapterIdentity);
        };
        if adapter_guid.is_nil() || *luid == 0 {
            return Err(NetworkError::AdapterIdentity);
        }
        let observed = inspect_adapter_state(adapter)?.ok_or(NetworkError::AdapterIdentity)?;
        let result = Self {
            adapter: adapter.clone(),
            luid: *luid,
            index: observed.interface_index,
            labels,
            owned: Vec::with_capacity(labels.iter().len() * 2),
        };
        result.verify_interface()?;
        result.check_routes(false)?;
        for ip in addresses(labels) {
            if address_exists(*luid, ip)? {
                return Err(NetworkError::AddressConflict);
            }
        }
        Ok(result)
    }

    pub(in crate::windows) fn luid(&self) -> u64 {
        self.luid
    }

    fn identity(&self) -> Result<bool, NetworkError> {
        match inspect_adapter_state(&self.adapter)? {
            None => Ok(false),
            Some(found) if found.interface_index == self.index => Ok(true),
            _ => Err(NetworkError::AdapterIdentity),
        }
    }

    fn verify_interface(&self) -> Result<(), NetworkError> {
        if !self.identity()? {
            return Err(NetworkError::AdapterIdentity);
        }
        for family in [AF_INET, AF_INET6] {
            let row = get_interface(self.luid, family)?;
            if row.InterfaceIndex != self.index
                || row.WeakHostSend
                || row.WeakHostReceive
                || row.ForwardingEnabled
                || !row.Connected
                || row.DisableDefaultRoutes
            {
                return Err(NetworkError::AdapterIdentity);
            }
        }
        Ok(())
    }

    fn check_routes(&self, installed: bool) -> Result<(), NetworkError> {
        let mut table = ptr::null_mut();
        // SAFETY: IP Helper supplies a single allocation with both families.
        check("GetIpForwardTable2 (application)", unsafe {
            GetIpForwardTable2(AF_UNSPEC, &mut table)
        })?;
        let table =
            ObservedRouteTable(NonNull::new(table).ok_or(NetworkError::RouteSnapshotMissing)?);
        let routes = table.rows()?;
        for pair in self.labels.iter() {
            validate_routes(routes, pair, self.luid, self.index, installed)?;
        }
        Ok(())
    }

    /// The caller owns the deny rules and has persisted the device identity
    /// and ingress nonce. Never adopt a row after a failed create.
    pub(in crate::windows) fn assign(&mut self) -> Result<(), NetworkError> {
        if !self.owned.is_empty() {
            return Err(NetworkError::AddressConflict);
        }
        for ip in addresses(self.labels) {
            self.verify_interface()?;
            let mut row = address_row(self.luid, host_network(ip))?;
            row.SkipAsSource = true;
            // SAFETY: row contains the verified LUID and one derived host address.
            check("CreateUnicastIpAddressEntry (application)", unsafe {
                CreateUnicastIpAddressEntry(&row)
            })?;
            self.owned.push(ip);
        }
        self.verify()
    }

    pub(in crate::windows) fn verify(&self) -> Result<(), NetworkError> {
        self.verify_interface()?;
        if !self.owned.iter().copied().eq(addresses(self.labels)) {
            return Err(NetworkError::AddressConflict);
        }
        for &ip in &self.owned {
            let row = find_address(self.luid, ip)?.ok_or(NetworkError::AddressConflict)?;
            if !self.same_address(&row, ip)? || row.DadState != IpDadStatePreferred {
                return Err(NetworkError::AddressConflict);
            }
        }
        self.check_routes(true)
    }

    fn same_address(
        &self,
        row: &MIB_UNICASTIPADDRESS_ROW,
        ip: IpAddr,
    ) -> Result<bool, NetworkError> {
        let (address, scope) = ip_from_sockaddr(&row.Address)?;
        Ok(address == ip
            && scope == 0
            && self.labels.contains(ip)
            && luid_value(row.InterfaceLuid) == self.luid
            && row.InterfaceIndex == self.index
            && row.OnLinkPrefixLength == host_network(ip).prefix_len()
            && row.SkipAsSource
            && row.PrefixOrigin == IpPrefixOriginManual
            && row.SuffixOrigin == IpSuffixOriginManual)
    }

    pub(in crate::windows) fn retire(&mut self) -> Result<(), NetworkError> {
        let mut error = None;
        for i in (0..self.owned.len()).rev() {
            let result = self.retire_one(self.owned[i]);
            if result.is_ok() {
                self.owned.remove(i);
            }
            retain_first_error(&mut error, result);
        }
        error.map_or(Ok(()), Err)
    }

    fn retire_one(&self, ip: IpAddr) -> Result<(), NetworkError> {
        if !self.identity()? {
            return Ok(());
        }
        let Some(row) = find_address(self.luid, ip)? else {
            return Ok(());
        };
        if !self.same_address(&row, ip)? || !self.identity()? {
            return Err(NetworkError::AddressConflict);
        }
        // SAFETY: only an exact, read-back row created by this owner can reach deletion.
        let status = unsafe { DeleteUnicastIpAddressEntry(&row) };
        if status != ERROR_NOT_FOUND && status != ERROR_FILE_NOT_FOUND {
            check("DeleteUnicastIpAddressEntry (application)", status)?;
        }
        if self.identity()? && address_exists(self.luid, ip)? {
            return Err(NetworkError::AddressConflict);
        }
        Ok(())
    }
}

impl Drop for SourceInstallation {
    fn drop(&mut self) {
        if !self.owned.is_empty() && self.retire().is_err() {
            tracing::warn!("application source retirement remains unconfirmed");
        }
    }
}

fn addresses(labels: SourceLabels) -> impl Iterator<Item = IpAddr> {
    labels
        .iter()
        .flat_map(|p| [IpAddr::V4(p.ipv4), IpAddr::V6(p.ipv6)])
}

fn validate_routes(
    routes: &[MIB_IPFORWARD_ROW2],
    pair: SourcePair,
    luid: u64,
    index: u32,
    installed: bool,
) -> Result<(), NetworkError> {
    let mut seen = [false; 2];
    for route in routes {
        let len = route.DestinationPrefix.PrefixLength;
        if len == 0 || route.ValidLifetime == 0 {
            continue;
        }
        let (prefix, _) = ip_from_sockaddr(&route.DestinationPrefix.Prefix)?;
        let network = IpNet::new(prefix, len).map_err(|_| NetworkError::RouteSnapshotChanged)?;
        let ip = if prefix.is_ipv4() {
            IpAddr::V4(pair.ipv4)
        } else {
            IpAddr::V6(pair.ipv6)
        };
        if !network.contains(&ip) {
            continue;
        }
        let slot = usize::from(ip.is_ipv6());
        if !installed
            || seen[slot]
            || network != host_network(ip)
            || route.InterfaceIndex != index
            || luid_value(route.InterfaceLuid) != luid
            || !route.Loopback
        {
            return Err(NetworkError::AddressConflict);
        }
        seen[slot] = true;
    }
    if installed && seen != [true, true] {
        return Err(NetworkError::AddressConflict);
    }
    Ok(())
}
