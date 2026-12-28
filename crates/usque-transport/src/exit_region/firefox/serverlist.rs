//! Mozilla Remote Settings `vpn-serverlist` parser and JEXL filter evaluator.
//! Mirrors ArmanVPN's `serverlist` + `ConnectCandidates` and FoxyVPN's `ServerListClient`.
use super::{Error, Node};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::collections::HashSet;
use uuid::Uuid;

const RECOMMENDED_COUNTRY_CODE: &str = "REC";
const EXCLUDED_COUNTRY_NAME: &str = "CatchAll Anycast";
const DEFAULT_SERVER_PORT: u16 = 443;
const MAX_NODES: usize = 512;

#[derive(Deserialize)]
struct Envelope {
    #[serde(default)]
    data: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
struct Record {
    #[serde(default)]
    country: Option<CountryRecord>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    code: String,
    #[serde(default)]
    cities: Vec<CityRecord>,
    #[serde(default)]
    filter_expression: String,
}

#[derive(Deserialize)]
struct CountryRecord {
    #[serde(default)]
    name: String,
    #[serde(default)]
    code: String,
    #[serde(default)]
    cities: Vec<CityRecord>,
    #[serde(default)]
    filter_expression: String,
}

#[derive(Deserialize)]
struct CityRecord {
    #[serde(default)]
    servers: Vec<ServerRecord>,
}

#[derive(Deserialize)]
struct ServerRecord {
    #[serde(default)]
    hostname: String,
    #[serde(default)]
    port: u16,
    #[serde(default)]
    quarantined: bool,
    #[serde(default)]
    protocols: Vec<ProtocolRecord>,
}

#[derive(Deserialize)]
struct ProtocolRecord {
    #[serde(default)]
    name: String,
    #[serde(default)]
    host: String,
    #[serde(default)]
    port: u16,
    #[serde(default)]
    scheme: String,
}

fn deterministic_node_id(country: &str, authority: &str) -> Uuid {
    let mut hasher = Sha256::new();
    hasher.update(b"usque-firefox-node\0");
    hasher.update(country.as_bytes());
    hasher.update(b"\0");
    hasher.update(authority.as_bytes());
    let digest = hasher.finalize();
    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    // Set UUID v5/RFC 4122 variant bits so it is never nil.
    bytes[6] = (bytes[6] & 0x0f) | 0x50;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Uuid::from_bytes(bytes)
}

fn is_valid_edge_host(host: &str) -> bool {
    let host = host.trim();
    if host.is_empty()
        || host.len() > 253
        || host.starts_with('.')
        || host.ends_with('.')
        || !host.contains('.')
        || host.parse::<std::net::IpAddr>().is_ok()
    {
        return false;
    }
    host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

fn parse_authority(host: &str, port: u16) -> Option<http::uri::Authority> {
    let host = host.trim().to_ascii_lowercase();
    if !is_valid_edge_host(&host) || port == 0 {
        return None;
    }
    let raw = if port == DEFAULT_SERVER_PORT {
        host
    } else {
        format!("{host}:{port}")
    };
    raw.parse().ok()
}

pub(crate) fn parse_server_list(
    raw_json: &[u8],
    firefox_version: &str,
    client_country: Option<&str>,
) -> Result<Vec<Node>, Error> {
    let envelope: Envelope = serde_json::from_slice(raw_json).map_err(|_| Error::Account)?;
    let mut nodes = Vec::new();
    let mut seen = HashSet::new();

    for item in envelope.data {
        let Ok(record) = serde_json::from_value::<Record>(item) else {
            continue;
        };
        let (name, code, cities, filter_expression) = match record.country {
            Some(nested) => (
                nested.name,
                nested.code,
                nested.cities,
                if record.filter_expression.is_empty() {
                    nested.filter_expression
                } else {
                    record.filter_expression
                },
            ),
            None => (
                record.name,
                record.code,
                record.cities,
                record.filter_expression,
            ),
        };
        let expr = filter_expression.trim();
        if !expr.is_empty() && !evaluate_filter_expression(expr, firefox_version, client_country) {
            continue;
        }
        let code = code.trim().to_ascii_uppercase();
        if code.is_empty()
            || code == RECOMMENDED_COUNTRY_CODE
            || name.trim().eq_ignore_ascii_case(EXCLUDED_COUNTRY_NAME)
        {
            continue;
        }
        let Ok(iso) = usque_geo::CountryCode::parse(&code) else {
            continue;
        };
        let country = iso.as_str().to_owned();

        for city in cities {
            for server in city.servers {
                if server.quarantined {
                    continue;
                }
                let server_port = if server.port == 0 {
                    DEFAULT_SERVER_PORT
                } else {
                    server.port
                };
                let mut candidates = Vec::new();
                if server.protocols.is_empty() {
                    if let Some(authority) = parse_authority(&server.hostname, server_port) {
                        candidates.push(authority);
                    }
                } else {
                    for proto in &server.protocols {
                        if proto.name != "connect" {
                            continue;
                        }
                        let scheme = proto.scheme.trim();
                        if !scheme.is_empty() && !scheme.eq_ignore_ascii_case("https") {
                            continue;
                        }
                        let host = if proto.host.trim().is_empty() {
                            &server.hostname
                        } else {
                            &proto.host
                        };
                        let port = if proto.port == 0 {
                            server_port
                        } else {
                            proto.port
                        };
                        if let Some(authority) = parse_authority(host, port) {
                            candidates.push(authority);
                        }
                    }
                }
                for authority in candidates {
                    if nodes.len() >= MAX_NODES {
                        break;
                    }
                    let key = (country.clone(), authority.as_str().to_owned());
                    if seen.insert(key) {
                        let id = deterministic_node_id(&country, authority.as_str());
                        nodes.push(Node {
                            id,
                            country: country.clone(),
                            authority,
                        });
                    }
                }
            }
        }
    }
    if nodes.is_empty() {
        return Err(Error::Account);
    }
    Ok(nodes)
}

/// Evaluates Mozilla Remote Settings JEXL conjunctions of `env.version | versionCompare(...)`
/// and `env.country == / != / === / !==`. Unsupported expressions fail closed (false).
pub(crate) fn evaluate_filter_expression(
    expr: &str,
    firefox_version: &str,
    client_country: Option<&str>,
) -> bool {
    if expr.contains("||") {
        return false;
    }
    let version = if firefox_version.trim().is_empty() {
        super::fxa::DEFAULT_FIREFOX_VERSION
    } else {
        firefox_version.trim()
    };
    for raw_term in expr.split("&&") {
        let mut term = raw_term.trim();
        while term.starts_with('(') && term.ends_with(')') && term.len() >= 2 {
            term = term[1..term.len() - 1].trim();
        }
        if let Some(matched) = eval_version_term(term, version) {
            if !matched {
                return false;
            }
            continue;
        }
        if let Some(matched) = eval_country_term(term, client_country.unwrap_or("")) {
            if !matched {
                return false;
            }
            continue;
        }
        return false;
    }
    true
}

fn eval_version_term(term: &str, version: &str) -> Option<bool> {
    let rest = term.strip_prefix("env.version")?.trim_start();
    let rest = rest.strip_prefix('|')?.trim_start();
    let rest = rest.strip_prefix("versionCompare")?.trim_start();
    let rest = rest.strip_prefix('(')?.trim_start();
    let quote = rest.bytes().next()?;
    if quote != b'"' && quote != b'\'' {
        return None;
    }
    let after_open = &rest[1..];
    let close_quote = after_open.find(quote as char)?;
    let reference = &after_open[..close_quote];
    let rest = after_open[close_quote + 1..].trim_start();
    let rest = rest.strip_prefix(')')?.trim_start();
    let (op, rest) = parse_op(rest)?;
    let want: i32 = rest.trim().parse().ok()?;
    let got = match compare_versions(version, reference) {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    };
    Some(compare_ints(got, op, want))
}

fn eval_country_term(term: &str, client_country: &str) -> Option<bool> {
    let rest = term.strip_prefix("env.country")?.trim_start();
    let (op, rest) = parse_eq_op(rest)?;
    let rest = rest.trim();
    let quote = rest.bytes().next()?;
    if (quote != b'"' && quote != b'\'') || !rest.ends_with(quote as char) || rest.len() < 2 {
        return None;
    }
    let target = &rest[1..rest.len() - 1];
    let equal = client_country.trim().eq_ignore_ascii_case(target);
    Some(match op {
        "==" | "===" => equal,
        "!=" | "!==" => !equal,
        _ => return None,
    })
}

fn parse_op(s: &str) -> Option<(&'static str, &str)> {
    for op in ["<=", ">=", "===", "!==", "==", "!=", "<", ">"] {
        if let Some(rest) = s.strip_prefix(op) {
            return Some((op, rest));
        }
    }
    None
}

fn parse_eq_op(s: &str) -> Option<(&'static str, &str)> {
    for op in ["===", "!==", "==", "!="] {
        if let Some(rest) = s.strip_prefix(op) {
            return Some((op, rest));
        }
    }
    None
}

fn compare_ints(got: i32, op: &str, want: i32) -> bool {
    match op {
        "<" => got < want,
        "<=" => got <= want,
        ">" => got > want,
        ">=" => got >= want,
        "==" | "===" => got == want,
        "!=" | "!==" => got != want,
        _ => false,
    }
}

/// Compare two Mozilla toolkit version strings (`nsIVersionComparator`).
pub(crate) fn compare_versions(a: &str, b: &str) -> Ordering {
    let a_parts: Vec<&str> = a.split('.').collect();
    let b_parts: Vec<&str> = b.split('.').collect();
    let max_len = a_parts.len().max(b_parts.len());
    for i in 0..max_len {
        let ap = a_parts.get(i).copied().unwrap_or("");
        let bp = b_parts.get(i).copied().unwrap_or("");
        let ord = compare_version_part(parse_version_part(ap), parse_version_part(bp));
        if ord != Ordering::Equal {
            return ord;
        }
    }
    Ordering::Equal
}

struct VersionPart<'a> {
    num_a: i64,
    str_b: Option<&'a str>,
    num_c: i64,
    extra_d: Option<&'a str>,
}

fn parse_version_part(part: &str) -> VersionPart<'_> {
    if part.is_empty() {
        return VersionPart {
            num_a: 0,
            str_b: None,
            num_c: 0,
            extra_d: None,
        };
    }
    if part == "*" {
        return VersionPart {
            num_a: i32::MAX as i64,
            str_b: None,
            num_c: 0,
            extra_d: None,
        };
    }
    let (num_a, rest) = leading_int(part);
    if rest.starts_with('+') {
        return VersionPart {
            num_a: num_a.saturating_add(1),
            str_b: Some("pre"),
            num_c: 0,
            extra_d: None,
        };
    }
    if rest.is_empty() {
        return VersionPart {
            num_a,
            str_b: None,
            num_c: 0,
            extra_d: None,
        };
    }
    let Some(idx) = rest.find(|c: char| c.is_ascii_digit() || c == '+' || c == '-') else {
        return VersionPart {
            num_a,
            str_b: Some(rest),
            num_c: 0,
            extra_d: None,
        };
    };
    let str_b = (idx > 0).then_some(&rest[..idx]);
    let (num_c, extra) = leading_int(&rest[idx..]);
    let extra_d = (!extra.is_empty()).then_some(extra);
    VersionPart {
        num_a,
        str_b,
        num_c,
        extra_d,
    }
}

fn leading_int(s: &str) -> (i64, &str) {
    let bytes = s.as_bytes();
    let mut end = 0;
    if end < bytes.len() && (bytes[end] == b'-' || bytes[end] == b'+') {
        end += 1;
    }
    let digits_start = end;
    while end < bytes.len() && bytes[end].is_ascii_digit() {
        end += 1;
    }
    if end == digits_start {
        return (0, s);
    }
    match s[..end].parse::<i64>() {
        Ok(n) => (n, &s[end..]),
        Err(_) => (0, &s[end..]),
    }
}

fn compare_opt_str(a: Option<&str>, b: Option<&str>) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => a.cmp(b),
    }
}

fn compare_version_part(a: VersionPart<'_>, b: VersionPart<'_>) -> Ordering {
    a.num_a
        .cmp(&b.num_a)
        .then_with(|| compare_opt_str(a.str_b, b.str_b))
        .then_with(|| a.num_c.cmp(&b.num_c))
        .then_with(|| compare_opt_str(a.extra_d, b.extra_d))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_records_and_extracts_connect_nodes() {
        let json = br#"{
          "data": [
            {
              "name": "CatchAll Anycast",
              "code": "REC",
              "cities": [{"name": "Any", "code": "any", "servers": [{"hostname": "any.m1.fastly-masque.net", "port": 443}]}]
            },
            {
              "name": "Japan",
              "code": "jp",
              "filter_expression": "env.version | versionCompare(\"150.0\") >= 0",
              "cities": [{
                "name": "Tokyo",
                "code": "tyo",
                "servers": [
                  {
                    "hostname": "jp1.m1.fastly-masque.net",
                    "port": 443,
                    "quarantined": false,
                    "protocols": [
                      {"name": "connect", "host": "jp1.m1.fastly-masque.net", "port": 443, "scheme": "https"},
                      {"name": "masque", "host": "jp1.m1.fastly-masque.net", "port": 443}
                    ]
                  },
                  {
                    "hostname": "jp-bad.m1.fastly-masque.net",
                    "port": 443,
                    "quarantined": true
                  }
                ]
              }]
            },
            {
              "name": "Germany",
              "code": "DE",
              "filter_expression": "env.version | versionCompare(\"999.0\") >= 0",
              "cities": [{"name": "Frankfurt", "code": "fra", "servers": [{"hostname": "de1.m1.fastly-masque.net", "port": 443}]}]
            }
          ]
        }"#;
        let nodes = parse_server_list(json, "160.0a1", None).unwrap();
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].country, "JP");
        assert_eq!(nodes[0].authority.as_str(), "jp1.m1.fastly-masque.net");
        assert!(!nodes[0].id.is_nil());
    }

    #[test]
    fn version_comparator_matches_mozilla_semantics() {
        assert_eq!(compare_versions("160.0", "160.0a1"), Ordering::Greater);
        assert_eq!(compare_versions("160.0a2", "160.0a1"), Ordering::Greater);
        assert_eq!(compare_versions("158.0", "158.0.0"), Ordering::Equal);
        assert_eq!(compare_versions("158.0+", "158.1a1"), Ordering::Greater);
        assert_eq!(compare_versions("158.0+", "159.0a1"), Ordering::Less);
        assert!(!evaluate_filter_expression(
            "env.version | versionCompare('150.0') >= 0 || true",
            "160.0",
            None
        ));
    }
}
