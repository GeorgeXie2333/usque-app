//! Restricted, inert data import. This intentionally does not deserialize a
//! provider configuration. Only scalars in a supported list can become rules.
use super::{MAX_TARGETS, TargetKind};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputMode {
    Exact,
    Suffix,
    Cidr,
    Keyword,
    Auto,
    Classical,
    Template,
}

#[derive(Debug, Serialize)]
pub struct Row {
    line: usize,
    kind: TargetKind,
    value: String,
    no_resolve: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    destination: Option<String>,
    extracted_host: bool,
}

#[derive(Debug, Serialize)]
struct Issue {
    line: usize,
    code: &'static str,
}

#[derive(Debug, Default, Serialize)]
pub struct Conversion {
    rows: Vec<Row>,
    issues: Vec<Issue>,
    errors: usize,
    duplicates: usize,
    ignored_sections: usize,
    ready: bool,
}

impl Conversion {
    fn issue(&mut self, line: usize, code: &'static str) {
        self.errors += 1;
        if self.issues.len() < 64 {
            self.issues.push(Issue { line, code });
        }
    }
}

fn scalar(input: &str) -> Option<&str> {
    if input.is_empty() || input.chars().any(char::is_control) {
        return None;
    }
    if input.starts_with(['\'', '"']) {
        let q = input.chars().next()?;
        let inner = input.strip_prefix(q)?.strip_suffix(q)?;
        return (!inner.contains([q, '\\'])).then_some(inner);
    }
    (!input.starts_with(['[', '{', '|', '>', '!', '&', '*', '%'])
        && !input.contains(" #")
        && !input.contains(": "))
    .then_some(input)
}

fn parse(mode: InputMode, raw: &str, line: usize) -> Result<Row, &'static str> {
    let mut fields = raw.split(',').map(str::trim);
    let first = fields.next().ok_or("invalid")?;
    let mut destination = None;
    let mut no_resolve = false;
    let (kind, input) = if matches!(mode, InputMode::Classical | InputMode::Template)
        || (mode == InputMode::Auto && raw.contains(',') && !first.contains("://"))
    {
        let kind = match first.to_ascii_uppercase().as_str() {
            "DOMAIN" => TargetKind::Exact,
            "DOMAIN-SUFFIX" => TargetKind::Suffix,
            "DOMAIN-KEYWORD" => TargetKind::Keyword,
            "IP-CIDR" | "IP-CIDR6" => TargetKind::Cidr,
            "MATCH" | "FINAL" => return Err("catch_all"),
            "NETWORK" | "DST-PORT" | "SRC-PORT" | "IN-PORT" | "PORT" => {
                return Err("port_protocol");
            }
            "IP-ASN" | "GEOIP" | "GEOSITE" | "RULE-SET" => return Err("external"),
            "PROCESS-NAME" | "PROCESS-PATH" | "PROCESS-NAME-REGEX" => return Err("process"),
            _ => return Err("unsupported"),
        };
        let arg = fields.next().ok_or("invalid")?;
        if arg.contains("://") || (first.eq_ignore_ascii_case("IP-CIDR6") && !arg.contains(':')) {
            return Err("invalid");
        }
        if mode == InputMode::Template {
            let label = fields.next().ok_or("destination")?;
            if label.is_empty()
                || label.len() > 96
                || label.contains([':', '/', '@', '?', '#', '[', ']', '{', '}', '&', '*'])
                || label.eq_ignore_ascii_case("no-resolve")
            {
                return Err("destination");
            }
            destination = Some(label.to_owned());
        }
        if let Some(flag) = fields.next() {
            if kind != TargetKind::Cidr
                || !flag.eq_ignore_ascii_case("no-resolve")
                || fields.next().is_some()
            {
                return Err("extra_condition");
            }
            no_resolve = true;
        }
        (kind, arg)
    } else {
        match mode {
            InputMode::Cidr => (TargetKind::Cidr, raw),
            InputMode::Suffix => (TargetKind::Suffix, raw),
            InputMode::Keyword => (TargetKind::Keyword, raw),
            InputMode::Auto if raw.starts_with("+.") => (TargetKind::Suffix, &raw[2..]),
            InputMode::Auto if TargetKind::Cidr.canonical(raw).is_some() => (TargetKind::Cidr, raw),
            _ => (TargetKind::Exact, raw),
        }
    };
    let value = kind.canonical(input).ok_or("invalid")?;
    Ok(Row {
        line,
        kind,
        value,
        no_resolve,
        destination,
        extracted_host: input.contains("://"),
    })
}

pub fn convert_rules(mode: InputMode, text: &str) -> Conversion {
    let mut report = Conversion::default();
    if text.len() > 96 * 1024 {
        report.issue(1, "limit");
        return report;
    }
    let template = mode == InputMode::Template;
    let mut active = !template;
    let mut block = false;
    let mut labels = HashSet::new();
    let mut seen = HashSet::new();
    let mut indent = None;
    let mut total = 0;
    for (i, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let n = i + 1;
        let raw = line.trim();
        if raw.is_empty() || raw.starts_with('#') {
            continue;
        }
        if n > 4096 {
            report.issue(n, "limit");
            break;
        }
        if line.contains('\t') || raw.len() > 4096 {
            report.issue(n, "invalid");
            continue;
        }
        let content = raw.split_once(" #").map_or(raw, |(s, _)| s.trim_end());
        if template && !line.starts_with(' ') && !content.starts_with('-') {
            active = content == "rules:";
            if !active {
                report.ignored_sections += 1;
                if content.starts_with("rules:") {
                    report.issue(n, "unsupported");
                }
                continue;
            }
        }
        if !active {
            continue;
        }
        if (template && content == "rules:") || (!template && content == "payload:") {
            if block || !report.rows.is_empty() {
                report.issue(n, "section");
            }
            block = true;
            continue;
        }
        let source = if let Some(v) = content.strip_prefix("- ") {
            let width = line.len() - line.trim_start().len();
            if *indent.get_or_insert(width) != width {
                report.issue(n, "section");
                continue;
            }
            v.trim()
        } else if block || template || indent.is_some() {
            report.issue(n, "section");
            continue;
        } else {
            content
        };
        let Some(value) = scalar(source) else {
            report.issue(n, "invalid");
            continue;
        };
        let row = match parse(mode, value, n) {
            Err(code) => {
                report.issue(n, code);
                continue;
            }
            Ok(row) => row,
        };
        if let Some(destination) = &row.destination {
            labels.insert(destination.clone());
            if labels.len() > 1 {
                report.issue(n, "order");
            }
        }
        if !seen.insert((
            row.kind,
            row.value.clone(),
            row.destination.clone(),
            row.no_resolve,
        )) {
            report.duplicates += 1;
            continue;
        }
        total += row.value.len();
        if report.rows.len() >= MAX_TARGETS || total > 64 * 1024 {
            report.issue(n, "limit");
            break;
        }
        report.rows.push(row);
    }
    if report.rows.is_empty() && report.errors == 0 {
        report.issue(1, "empty");
    }
    report.ready = report.errors == 0;
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_and_payload_are_exact_and_never_return_url_secrets() {
        let data = "payload:\n  - 'DOMAIN,Login.Example.'\n  - DOMAIN-SUFFIX,example.org\n  - IP-CIDR6,2001:db8::1/64,no-resolve\n  - DOMAIN-KEYWORD,News";
        let result = convert_rules(InputMode::Classical, data);
        assert!(result.ready);
        assert_eq!(result.rows[0].value, "login.example");
        assert_eq!(result.rows[1].kind, TargetKind::Suffix);
        assert_eq!(result.rows[2].value, "2001:db8::/64");
        assert!(result.rows[2].no_resolve);
        let result = convert_rules(
            InputMode::Auto,
            "+.example.org\nhttps://Shop.Example/path?token=hidden\nshop.example.\n192.0.2.1",
        );
        assert!(result.ready);
        assert_eq!(result.duplicates, 1);
        assert!(result.rows[1].extracted_host);
        assert!(!serde_json::to_string(&result).unwrap().contains("hidden"));
        let result = convert_rules(InputMode::Exact, "https://u:pass@example.org");
        assert!(!result.ready);
    }

    #[test]
    fn hostile_or_lossy_imports_are_only_line_numbered_previews() {
        let data = "proxies:\n  - password: marker\nrules:\n  - DOMAIN,example.com,Work\n  - DOMAIN-SUFFIX,example.com,Direct\n  - IP-ASN,123,US\n  - PROCESS-NAME,marker,JP\n  - DST-PORT,443,Work\n  - MATCH,Work\n  - NETWORK,udp,REJECT";
        let report = convert_rules(InputMode::Template, data);
        assert_eq!(report.errors, 6);
        assert_eq!(report.issues.last().unwrap().line, 10);
        assert!(!report.ready);
        assert!(!serde_json::to_string(&report).unwrap().contains("marker"));
        for data in [
            "payload:\n - !!binary a",
            "payload:\n - *alias",
            "DOMAIN,foo.com,PROXY",
            "payload:\n - [foo]",
            "payload:\n - valid.org\n   - bad.org",
            "*.example.com",
            "DOMAIN,test.org,no-resolve",
        ] {
            assert!(!convert_rules(InputMode::Auto, data).ready);
        }
    }

    proptest::proptest! {
        #[test]
        fn malformed_inputs_are_bounded_and_non_executable(text in ".{0,4096}"){
            for mode in [InputMode::Auto,InputMode::Classical,InputMode::Template]{
                let result=convert_rules(mode,&text);
                proptest::prop_assert!(result.rows.len()<=MAX_TARGETS && result.issues.len()<=64);
                proptest::prop_assert_eq!(result.ready,result.errors==0 && !result.rows.is_empty());
            }
        }
    }
}
