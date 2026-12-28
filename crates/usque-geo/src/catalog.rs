//! Offline V2Fly service snapshots. Only reviewed, embedded services may
//! supply supplements. External files are always interpreted literally.
use regex::{RegexSet, RegexSetBuilder};
use sha2::{Digest, Sha256};

use crate::mrs::{DomainKey, DomainMatch, Error, Kind, RuleSet};

pub const INDEX: &str = include_str!("../data/services/index.tsv");

macro_rules! catalog {
    ($($name:literal),+ $(,)?) => {
        pub const SERVICES: &[&str] = &[$($name),+];

        fn embedded(id: &str) -> Option<&'static [u8]> {
            match id {
                $($name => Some(include_bytes!(concat!("../data/services/", $name, ".mrs"))),)+
                _ => None,
            }
        }
    };
}

catalog!(
    "openai",
    "anthropic",
    "github",
    "telegram",
    "whatsapp",
    "signal",
    "discord",
    "line",
    "kakao",
    "youtube",
    "netflix",
    "spotify",
    "twitch",
    "steam",
    "bbc",
    "bilibili",
    "aparat",
    "naver",
    "rakuten",
    "shopee",
    "yandex",
    "vk",
    "google-gemini",
    "github-copilot",
    "onedrive",
    "icloud",
    "googlefcm",
    "apple-tvplus",
    "tiktok",
    "x",
    "disney",
    "instagram",
    "google",
    "microsoft",
    "apple",
    "meta",
);

pub struct Service {
    domains: RuleSet,
    extras: Option<RegexSet>,
    keywords: Vec<&'static str>,
}

impl Service {
    pub fn load(id: &str) -> Result<Self, Error> {
        let bytes = embedded(id).ok_or(Error::Invalid)?;
        let mut row = INDEX
            .lines()
            .skip(1)
            .map(|line| line.split('\t'))
            .find_map(|mut fields| (fields.next()? == id).then_some(fields))
            .ok_or(Error::Invalid)?;
        if row.next().ok_or(Error::Invalid)? != fingerprint(bytes) {
            return Err(Error::Invalid);
        }
        let domains = RuleSet::parse(bytes)?.require_kind(Kind::Domain)?;
        if row.next().and_then(|n| n.parse::<usize>().ok()) != Some(domains.source_count()) {
            return Err(Error::Invalid);
        }
        let mut patterns = Vec::new();
        let mut keywords = Vec::new();
        for field in row {
            match field.split_once(':') {
                Some(("regexp", pattern)) if !pattern.is_empty() => patterns.push(pattern),
                Some(("keyword", keyword)) if !keyword.is_empty() => keywords.push(keyword),
                _ => return Err(Error::Invalid),
            }
        }
        let extras = if patterns.is_empty() {
            None
        } else {
            Some(
                RegexSetBuilder::new(patterns)
                    .size_limit(1024 * 1024)
                    .dfa_size_limit(1024 * 1024)
                    .build()
                    .map_err(|_| Error::Invalid)?,
            )
        };
        Ok(Self {
            domains,
            keywords,
            extras,
        })
    }

    pub fn contains_domain(&self, host: &str) -> bool {
        DomainKey::new(host).is_some_and(|query| self.match_domain(&query).is_some())
    }

    pub fn match_domain(&self, query: &DomainKey<'_>) -> Option<DomainMatch> {
        if let Some(origin) = self.domains.match_domain(query) {
            return Some(origin);
        }
        if self
            .keywords
            .iter()
            .any(|keyword| query.name().contains(keyword))
        {
            return Some(DomainMatch::Keyword);
        }
        self.extras
            .as_ref()
            .is_some_and(|extras| extras.is_match(query.name()))
            .then_some(DomainMatch::Regex)
    }

    pub fn rule_count(&self) -> usize {
        self.domains.source_count()
            + self.keywords.len()
            + self.extras.as_ref().map_or(0, RegexSet::len)
    }

    pub fn domains(&self) -> &RuleSet {
        &self.domains
    }

    pub fn has_supplements(&self) -> bool {
        self.extras.is_some() || !self.keywords.is_empty()
    }
}

pub fn fingerprint(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_catalog_is_complete_and_matches_its_go_fixtures() {
        assert_eq!(INDEX.lines().count(), SERVICES.len() + 1);
        assert_eq!(SERVICES.len(), 36);
        for &id in SERVICES {
            let service = Service::load(id).unwrap();
            assert!(service.rule_count() > 0);
            assert!(!service.contains_domain("unrelated.invalid"));
        }
        assert!(Service::load("naver").unwrap().contains_domain("line.me"));
        assert!(
            Service::load("github")
                .unwrap()
                .contains_domain("www.github.com")
        );
        assert!(
            Service::load("openai")
                .unwrap()
                .contains_domain("chatgpt.com")
        );
    }

    #[test]
    fn supplements_are_exclusive_to_builtins() {
        let host = "chatgpt-async-webps-prod-east-123.webpubsub.azure.com";
        let service = Service::load("openai").unwrap();
        let external = RuleSet::parse(embedded("openai").unwrap()).unwrap();
        assert!(service.contains_domain(host));
        assert_eq!(
            service.match_domain(&DomainKey::new(host).unwrap()),
            Some(DomainMatch::Regex)
        );
        assert!(!service.contains_domain(&format!("bad/{}", host)));
        assert!(!external.contains_domain(host));
        assert_eq!(service.rule_count(), 30);
        assert_eq!(external.source_count(), 29);
        assert_eq!(Service::load("netflix").unwrap().rule_count(), 28);
    }
}
