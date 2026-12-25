use std::net::IpAddr;

/// Loopback and private addresses: a proxy, not a visitor.
const PRIVATE: [&str; 7] = [
    "127.0.0.0/8",
    "::1/128",
    "10.0.0.0/8",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "fc00::/7",
    "fe80::/10",
];

/// Whether the address is in one of the ranges, such as `10.0.0.0/8`, or is one of the addresses.
pub fn in_any<T: AsRef<str>>(ip: IpAddr, ranges: &[T]) -> bool {
    ranges.iter().any(|range| in_range(ip, range.as_ref()))
}

pub fn is_private(ip: IpAddr) -> bool {
    in_any(ip, &PRIVATE)
}

fn in_range(ip: IpAddr, range: &str) -> bool {
    let (network, bits) = match range.trim().split_once('/') {
        Some((network, bits)) => (network, bits.parse::<u32>().ok()),
        None => (range.trim(), Some(128)),
    };
    let (Ok(network), Some(bits)) = (network.parse::<IpAddr>(), bits) else {
        return false;
    };

    match (ip.to_canonical(), network.to_canonical()) {
        (IpAddr::V4(ip), IpAddr::V4(network)) => {
            let shift = 32 - bits.min(32);
            u32::from(ip).checked_shr(shift) == u32::from(network).checked_shr(shift)
        }
        (IpAddr::V6(ip), IpAddr::V6(network)) => {
            let shift = 128 - bits.min(128);
            u128::from(ip).checked_shr(shift) == u128::from(network).checked_shr(shift)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{in_any, is_private};

    #[test]
    fn an_address_matches_its_ranges() {
        let is = |ip: &str, range: &str| in_any(ip.parse().unwrap(), &[range]);

        assert!(is("203.0.113.9", "203.0.113.0/24"));
        assert!(is("203.0.113.9", "203.0.113.9"));
        assert!(is("2001:db8::1", "2001:db8::/32"));
        assert!(is("8.8.8.8", "0.0.0.0/0"));
        assert!(!is("203.0.114.9", "203.0.113.0/24"));
        assert!(!is("203.0.113.9", "nonsense"));
        assert!(is_private("::ffff:10.1.2.3".parse().unwrap()));
        assert!(!is_private("8.8.8.8".parse().unwrap()));
    }
}
