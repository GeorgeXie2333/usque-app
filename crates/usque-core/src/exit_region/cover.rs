//! Bounded, app-scoped cover packet sequences for direct-UDP exit-region
//! pre-migration warm-up. Raw host paths are never persisted or exposed.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use thiserror::Error;
use uuid::Uuid;

pub const COVER_DIR_NAME: &str = "region-cover";
pub const MAX_COVER_FILE_BYTES: usize = 64 * 1024;
pub const MAX_COVER_PACKETS: usize = 64;
pub const MAX_COVER_PACKET_BYTES: usize = 1500;
pub const MAX_COVER_REPEAT: u8 = 10;
pub const MAX_GREASE_PROBES: u8 = 16;
pub const MAX_COVER_STEP_DELAY_MS: u64 = 2_000;
pub const MAX_COVER_TOTAL_DURATION_MS: u64 = 5_000;
pub const MAX_STORED_COVERS: usize = 16;
pub const MAX_COVER_NAME_CHARS: usize = 96;
const MAX_STORED_JSON_BYTES: usize = 512 * 1024;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CoverError {
    #[error("cover file is empty")]
    Empty,
    #[error("cover file exceeds maximum size")]
    TooLarge,
    #[error("cover file format is invalid")]
    InvalidFormat,
    #[error("cover sequence has too many packets")]
    TooManyPackets,
    #[error("cover packet exceeds maximum UDP payload size")]
    PacketTooLarge,
    #[error("cover replay duration exceeds 5 seconds")]
    DurationTooLong,
    #[error("cover directive value is out of range")]
    InvalidParameter,
    #[error("maximum number of stored cover sequences reached")]
    StoreLimitReached,
    #[error("cover sequence not found")]
    NotFound,
    #[error("cover storage operation failed")]
    Storage,
}

impl CoverError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Empty => "REGION_COVER_EMPTY",
            Self::TooLarge => "REGION_COVER_TOO_LARGE",
            Self::InvalidFormat => "REGION_COVER_INVALID_FORMAT",
            Self::TooManyPackets => "REGION_COVER_TOO_MANY_PACKETS",
            Self::PacketTooLarge => "REGION_COVER_PACKET_TOO_LARGE",
            Self::DurationTooLong => "REGION_COVER_DURATION_TOO_LONG",
            Self::InvalidParameter => "REGION_COVER_INVALID_PARAMETER",
            Self::StoreLimitReached => "REGION_COVER_LIMIT_REACHED",
            Self::NotFound => "REGION_COVER_NOT_FOUND",
            Self::Storage => "REGION_COVER_STORAGE_FAILED",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionCoverPacket {
    pub delta_ms: u64,
    pub payload: Vec<u8>,
}

impl std::fmt::Debug for RegionCoverPacket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RegionCoverPacket")
            .field("delta_ms", &self.delta_ms)
            .field("payload_len", &self.payload.len())
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionCoverSequence {
    pub id: Uuid,
    pub display_name: String,
    pub packets: Vec<RegionCoverPacket>,
    pub repeat: u8,
    pub quic_probes: u8,
}

impl std::fmt::Debug for RegionCoverSequence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RegionCoverSequence")
            .field("id", &self.id)
            .field("packet_count", &self.packets.len())
            .field("total_bytes", &self.total_bytes())
            .field("duration_ms", &self.total_duration_ms())
            .field("repeat", &self.repeat)
            .field("quic_probes", &self.quic_probes)
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionCoverMetadata {
    pub id: Uuid,
    pub display_name: String,
    pub packet_count: usize,
    pub total_bytes: usize,
    pub duration_ms: u64,
    pub repeat: u8,
    pub quic_probes: u8,
}

impl RegionCoverSequence {
    pub fn total_bytes(&self) -> usize {
        self.packets.iter().map(|packet| packet.payload.len()).sum()
    }

    pub fn total_duration_ms(&self) -> u64 {
        let single_pass = self
            .packets
            .iter()
            .fold(0u64, |acc, packet| acc.saturating_add(packet.delta_ms));
        single_pass.saturating_mul(u64::from(self.repeat))
    }

    pub fn metadata(&self) -> RegionCoverMetadata {
        RegionCoverMetadata {
            id: self.id,
            display_name: self.display_name.clone(),
            packet_count: self.packets.len(),
            total_bytes: self.total_bytes(),
            duration_ms: self.total_duration_ms(),
            repeat: self.repeat,
            quic_probes: self.quic_probes,
        }
    }

    pub fn validate(&self) -> Result<(), CoverError> {
        if self.id.is_nil() {
            return Err(CoverError::InvalidFormat);
        }
        if self.display_name.is_empty()
            || self.display_name.chars().count() > MAX_COVER_NAME_CHARS
            || self.display_name.chars().any(char::is_control)
        {
            return Err(CoverError::InvalidFormat);
        }
        if self.repeat == 0 || self.repeat > MAX_COVER_REPEAT {
            return Err(CoverError::InvalidParameter);
        }
        if self.quic_probes > MAX_GREASE_PROBES {
            return Err(CoverError::InvalidParameter);
        }
        if self.packets.is_empty() {
            return Err(CoverError::Empty);
        }
        if self.packets.len() > MAX_COVER_PACKETS {
            return Err(CoverError::TooManyPackets);
        }
        let mut single_pass_ms: u64 = 0;
        for packet in &self.packets {
            if packet.payload.is_empty() {
                return Err(CoverError::InvalidFormat);
            }
            if packet.payload.len() > MAX_COVER_PACKET_BYTES {
                return Err(CoverError::PacketTooLarge);
            }
            if packet.delta_ms > MAX_COVER_STEP_DELAY_MS {
                return Err(CoverError::DurationTooLong);
            }
            single_pass_ms = single_pass_ms
                .checked_add(packet.delta_ms)
                .ok_or(CoverError::DurationTooLong)?;
        }
        let total_ms = single_pass_ms
            .checked_mul(u64::from(self.repeat))
            .ok_or(CoverError::DurationTooLong)?;
        if total_ms > MAX_COVER_TOTAL_DURATION_MS {
            return Err(CoverError::DurationTooLong);
        }
        Ok(())
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct ParsedCover {
    pub display_name: String,
    pub packets: Vec<RegionCoverPacket>,
    pub repeat: u8,
    pub quic_probes: u8,
}

pub fn sanitize_display_name(raw_name: &str, binary: bool) -> String {
    let base = raw_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>();
    let trimmed = base.trim();
    if trimmed.is_empty() {
        return if binary {
            "cover.bin".to_owned()
        } else {
            "cover.hex".to_owned()
        };
    }
    let mut out = String::new();
    for ch in trimmed.chars().take(MAX_COVER_NAME_CHARS) {
        out.push(ch);
    }
    out
}

pub fn parse_cover_bytes(name: &str, raw: &[u8]) -> Result<ParsedCover, CoverError> {
    if raw.is_empty() {
        return Err(CoverError::Empty);
    }
    if raw.len() > MAX_COVER_FILE_BYTES {
        return Err(CoverError::TooLarge);
    }
    let is_bin = name.trim().to_ascii_lowercase().ends_with(".bin");
    let display_name = sanitize_display_name(name, is_bin);
    if is_bin {
        if raw.len() > MAX_COVER_PACKET_BYTES {
            return Err(CoverError::PacketTooLarge);
        }
        return Ok(ParsedCover {
            display_name,
            packets: vec![RegionCoverPacket {
                delta_ms: 0,
                payload: raw.to_vec(),
            }],
            repeat: 1,
            quic_probes: 0,
        });
    }
    let text = decode_cover_text(raw).ok_or(CoverError::InvalidFormat)?;
    let mut repeat: u8 = 1;
    let mut quic_probes: u8 = 0;
    let mut packets = Vec::new();
    for raw_line in text.lines() {
        let stripped = strip_comment(raw_line).trim();
        if stripped.is_empty() {
            continue;
        }
        if let Some((key, value)) = stripped.split_once('=') {
            let key = key.trim().to_ascii_lowercase();
            let value = value.trim();
            match key.as_str() {
                "repeat" => {
                    let parsed = value
                        .parse::<u8>()
                        .map_err(|_| CoverError::InvalidParameter)?;
                    if parsed == 0 || parsed > MAX_COVER_REPEAT {
                        return Err(CoverError::InvalidParameter);
                    }
                    repeat = parsed;
                }
                "quic_probes" | "grease_probes" => {
                    let parsed = value
                        .parse::<u8>()
                        .map_err(|_| CoverError::InvalidParameter)?;
                    if parsed > MAX_GREASE_PROBES {
                        return Err(CoverError::InvalidParameter);
                    }
                    quic_probes = parsed;
                }
                _ => return Err(CoverError::InvalidParameter),
            }
            continue;
        }
        if packets.len() >= MAX_COVER_PACKETS {
            return Err(CoverError::TooManyPackets);
        }
        let (delta_ms, hex_part) = split_delta_and_hex(stripped)?;
        if delta_ms > MAX_COVER_STEP_DELAY_MS {
            return Err(CoverError::DurationTooLong);
        }
        let payload = decode_hex_payload(hex_part)?;
        if payload.len() > MAX_COVER_PACKET_BYTES {
            return Err(CoverError::PacketTooLarge);
        }
        packets.push(RegionCoverPacket { delta_ms, payload });
    }
    let parsed = ParsedCover {
        display_name,
        packets,
        repeat,
        quic_probes,
    };
    let check = RegionCoverSequence {
        id: Uuid::from_u128(1),
        display_name: parsed.display_name.clone(),
        packets: parsed.packets.clone(),
        repeat: parsed.repeat,
        quic_probes: parsed.quic_probes,
    };
    check.validate()?;
    Ok(parsed)
}

fn strip_comment(line: &str) -> &str {
    let before_hash = line.split_once('#').map_or(line, |(head, _)| head);
    before_hash
        .split_once("//")
        .map_or(before_hash, |(head, _)| head)
}

fn decode_cover_text(raw: &[u8]) -> Option<String> {
    if let Some(rest) = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return std::str::from_utf8(rest).ok().map(ToOwned::to_owned);
    }
    if let Some(rest) = raw.strip_prefix(&[0xFF, 0xFE]) {
        return decode_utf16(rest, true);
    }
    if let Some(rest) = raw.strip_prefix(&[0xFE, 0xFF]) {
        return decode_utf16(rest, false);
    }
    if raw.len() >= 2 && raw.len().is_multiple_of(2) && looks_like_utf16le(raw) {
        return decode_utf16(raw, true);
    }
    std::str::from_utf8(raw).ok().map(ToOwned::to_owned)
}

fn looks_like_utf16le(raw: &[u8]) -> bool {
    let sample = &raw[..raw.len().min(64)];
    let odd_nuls = sample.chunks_exact(2).filter(|pair| pair[1] == 0).count();
    let even_nuls = sample.chunks_exact(2).filter(|pair| pair[0] == 0).count();
    odd_nuls > 0 && odd_nuls * 2 >= sample.len() / 2 && even_nuls == 0
}

fn decode_utf16(bytes: &[u8], little_endian: bool) -> Option<String> {
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let units = bytes
        .chunks_exact(2)
        .map(|pair| {
            if little_endian {
                u16::from_le_bytes([pair[0], pair[1]])
            } else {
                u16::from_be_bytes([pair[0], pair[1]])
            }
        })
        .collect::<Vec<_>>();
    String::from_utf16(&units).ok()
}

fn split_delta_and_hex(line: &str) -> Result<(u64, &str), CoverError> {
    if let Some((head, tail)) = line.split_once(':') {
        let head = head.trim();
        let ms_str = head
            .strip_suffix("ms")
            .or_else(|| head.strip_suffix("MS"))
            .unwrap_or(head)
            .trim();
        let delta_ms = ms_str
            .parse::<u64>()
            .map_err(|_| CoverError::InvalidFormat)?;
        return Ok((delta_ms, tail.trim()));
    }
    let tokens = line.split_whitespace().collect::<Vec<_>>();
    if tokens.len() >= 2 {
        let first = tokens[0];
        if let Some(prefix) = first
            .strip_suffix("ms")
            .or_else(|| first.strip_suffix("MS"))
            && !prefix.is_empty()
            && prefix.bytes().all(|b| b.is_ascii_digit())
        {
            let delta_ms = prefix
                .parse::<u64>()
                .map_err(|_| CoverError::InvalidFormat)?;
            let rest = line[first.len()..].trim();
            return Ok((delta_ms, rest));
        }
        // Match `<ms> <hex_payload>` (e.g. `25 aabbccdd...`) without
        // misclassifying space-separated hex bytes like `00 11 22 33`.
        if tokens.len() == 2
            && first.bytes().all(|b| b.is_ascii_digit())
            && tokens[1].len() >= 4
            && tokens[1].len().is_multiple_of(2)
            && tokens[1].bytes().all(|b| b.is_ascii_hexdigit())
        {
            let delta_ms = first
                .parse::<u64>()
                .map_err(|_| CoverError::InvalidFormat)?;
            return Ok((delta_ms, tokens[1]));
        }
    }
    Ok((0, line))
}

fn decode_hex_payload(input: &str) -> Result<Vec<u8>, CoverError> {
    let cleaned = input
        .strip_prefix("0x")
        .or_else(|| input.strip_prefix("0X"))
        .unwrap_or(input);
    let compact: String = cleaned.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.is_empty() || !compact.len().is_multiple_of(2) {
        return Err(CoverError::InvalidFormat);
    }
    let bytes = compact.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let hi = hex_nibble(pair[0]).ok_or(CoverError::InvalidFormat)?;
        let lo = hex_nibble(pair[1]).ok_or(CoverError::InvalidFormat)?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub struct RegionCoverStore {
    root: PathBuf,
}

impl RegionCoverStore {
    pub fn new(profile_dir: &Path) -> Self {
        Self {
            root: profile_dir.join(COVER_DIR_NAME),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn ensure_root(&self) -> Result<(), CoverError> {
        match fs::symlink_metadata(&self.root) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err(CoverError::Storage);
                }
                Ok(())
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                fs::create_dir_all(&self.root).map_err(|_| CoverError::Storage)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = fs::set_permissions(&self.root, fs::Permissions::from_mode(0o700));
                }
                Ok(())
            }
            Err(_) => Err(CoverError::Storage),
        }
    }

    fn entry_path(&self, id: Uuid) -> PathBuf {
        self.root.join(format!("{id}.json"))
    }

    fn read_entry(&self, path: &Path) -> Result<RegionCoverSequence, CoverError> {
        let meta = fs::symlink_metadata(path).map_err(|err| {
            if err.kind() == io::ErrorKind::NotFound {
                CoverError::NotFound
            } else {
                CoverError::Storage
            }
        })?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(CoverError::Storage);
        }
        let mut bytes = Vec::new();
        fs::File::open(path)
            .map_err(|_| CoverError::Storage)?
            .take(MAX_STORED_JSON_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| CoverError::Storage)?;
        if bytes.len() > MAX_STORED_JSON_BYTES {
            return Err(CoverError::Storage);
        }
        let seq: RegionCoverSequence =
            serde_json::from_slice(&bytes).map_err(|_| CoverError::InvalidFormat)?;
        seq.validate()?;
        Ok(seq)
    }

    pub fn list(&self) -> Result<Vec<RegionCoverMetadata>, CoverError> {
        match fs::symlink_metadata(&self.root) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(_) => return Err(CoverError::Storage),
            Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => {
                return Err(CoverError::Storage);
            }
            Ok(_) => {}
        }
        let mut items = Vec::new();
        let entries = fs::read_dir(&self.root).map_err(|_| CoverError::Storage)?;
        for entry in entries {
            let entry = entry.map_err(|_| CoverError::Storage)?;
            let name = entry.file_name();
            let Some(name_str) = name.to_str() else {
                continue;
            };
            let Some(stem) = name_str.strip_suffix(".json") else {
                continue;
            };
            let Ok(id) = Uuid::parse_str(stem) else {
                continue;
            };
            let path = self.entry_path(id);
            if let Ok(seq) = self.read_entry(&path)
                && seq.id == id
            {
                items.push(seq.metadata());
            }
        }
        items.sort_by(|a, b| {
            a.display_name
                .to_ascii_lowercase()
                .cmp(&b.display_name.to_ascii_lowercase())
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(items)
    }

    pub fn import(&self, name: &str, raw: &[u8]) -> Result<RegionCoverMetadata, CoverError> {
        let parsed = parse_cover_bytes(name, raw)?;
        self.ensure_root()?;
        let existing = self.list()?;
        if existing.len() >= MAX_STORED_COVERS {
            return Err(CoverError::StoreLimitReached);
        }
        let id = Uuid::new_v4();
        let sequence = RegionCoverSequence {
            id,
            display_name: parsed.display_name,
            packets: parsed.packets,
            repeat: parsed.repeat,
            quic_probes: parsed.quic_probes,
        };
        sequence.validate()?;
        let json = serde_json::to_vec(&sequence).map_err(|_| CoverError::Storage)?;
        if json.len() > MAX_STORED_JSON_BYTES {
            return Err(CoverError::Storage);
        }
        let mut tmp =
            tempfile::NamedTempFile::new_in(&self.root).map_err(|_| CoverError::Storage)?;
        tmp.write_all(&json).map_err(|_| CoverError::Storage)?;
        tmp.as_file().sync_all().map_err(|_| CoverError::Storage)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = tmp
                .as_file()
                .set_permissions(fs::Permissions::from_mode(0o600));
        }
        tmp.persist(self.entry_path(id))
            .map_err(|_| CoverError::Storage)?;
        #[cfg(unix)]
        if let Ok(dir) = fs::File::open(&self.root) {
            let _ = dir.sync_all();
        }
        Ok(sequence.metadata())
    }

    pub fn load(&self, id: Uuid) -> Result<RegionCoverSequence, CoverError> {
        if id.is_nil() {
            return Err(CoverError::NotFound);
        }
        let seq = self.read_entry(&self.entry_path(id))?;
        if seq.id != id {
            return Err(CoverError::InvalidFormat);
        }
        Ok(seq)
    }

    pub fn get_metadata(&self, id: Uuid) -> Result<RegionCoverMetadata, CoverError> {
        self.load(id).map(|seq| seq.metadata())
    }

    pub fn delete(&self, id: Uuid) -> Result<bool, CoverError> {
        if id.is_nil() {
            return Ok(false);
        }
        let path = self.entry_path(id);
        match fs::symlink_metadata(&path) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(_) => Err(CoverError::Storage),
            Ok(meta) if meta.file_type().is_symlink() || !meta.is_file() => {
                Err(CoverError::Storage)
            }
            Ok(_) => {
                fs::remove_file(&path).map_err(|_| CoverError::Storage)?;
                Ok(true)
            }
        }
    }

    pub fn clear_all(&self) -> Result<(), CoverError> {
        match fs::symlink_metadata(&self.root) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(CoverError::Storage),
            Ok(meta) if meta.file_type().is_symlink() => {
                fs::remove_file(&self.root).map_err(|_| CoverError::Storage)
            }
            Ok(meta) if meta.is_dir() => {
                fs::remove_dir_all(&self.root).map_err(|_| CoverError::Storage)
            }
            Ok(_) => Err(CoverError::Storage),
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum CoverCommand {
    List,
    Import { name: String },
    Get { id: Uuid },
    Delete { id: Uuid },
}

#[derive(Serialize)]
struct CoverCommandResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    covers: Option<Vec<RegionCoverMetadata>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cover: Option<RegionCoverMetadata>,
    #[serde(skip_serializing_if = "Option::is_none")]
    deleted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// Shared local JSON command handler used by both Desktop IPC and Android JNI.
/// Returns `(response_json, deleted_cover_id)` so callers can clear stale
/// profile references when a stored cover is deleted.
pub fn handle_cover_command(
    store: &RegionCoverStore,
    command_json: &str,
    file_bytes: &[u8],
) -> (String, Option<Uuid>) {
    let parsed: CoverCommand = match serde_json::from_str(command_json) {
        Ok(cmd) => cmd,
        Err(_) => {
            return (error_json("REGION_COVER_INVALID_REQUEST"), None);
        }
    };
    match parsed {
        CoverCommand::List => match store.list() {
            Ok(covers) => (
                serialize_response(CoverCommandResponse {
                    covers: Some(covers),
                    cover: None,
                    deleted: None,
                    error: None,
                }),
                None,
            ),
            Err(err) => (error_json(err.code()), None),
        },
        CoverCommand::Import { name } => match store.import(&name, file_bytes) {
            Ok(cover) => (
                serialize_response(CoverCommandResponse {
                    covers: None,
                    cover: Some(cover),
                    deleted: None,
                    error: None,
                }),
                None,
            ),
            Err(err) => (error_json(err.code()), None),
        },
        CoverCommand::Get { id } => match store.get_metadata(id) {
            Ok(cover) => (
                serialize_response(CoverCommandResponse {
                    covers: None,
                    cover: Some(cover),
                    deleted: None,
                    error: None,
                }),
                None,
            ),
            Err(err) => (error_json(err.code()), None),
        },
        CoverCommand::Delete { id } => match store.delete(id) {
            Ok(deleted) => (
                serialize_response(CoverCommandResponse {
                    covers: None,
                    cover: None,
                    deleted: Some(deleted),
                    error: None,
                }),
                deleted.then_some(id),
            ),
            Err(err) => (error_json(err.code()), None),
        },
    }
}

/// Clears any references to a deleted cover sequence across shared network
/// settings and saved/active scenarios so deletions never leave broken IDs.
pub fn clear_cover_references(config: &mut crate::AppConfig, deleted_id: Uuid) -> bool {
    let mut changed = false;
    let mut clear_region = |region: &mut Option<Box<super::ExitRegionSettings>>| {
        if let Some(region) = region.as_deref_mut()
            && region.cover_id == Some(deleted_id)
        {
            region.cover_id = None;
            changed = true;
        }
    };
    clear_region(&mut config.network.exit_region);
    for scenario in &mut config.scenarios {
        clear_region(&mut scenario.settings.exit_region);
    }
    if let Some(selection) = &mut config.scenario_selection {
        clear_region(&mut selection.settings.exit_region);
    }
    if let Some(record) = &mut config.last_scenario_switch {
        clear_region(&mut record.source.settings.exit_region);
        clear_region(&mut record.target.settings.exit_region);
        if let Some(selection) = &mut record.source.selection {
            clear_region(&mut selection.settings.exit_region);
        }
        if let Some(selection) = &mut record.target.selection {
            clear_region(&mut selection.settings.exit_region);
        }
    }
    changed
}

fn error_json(code: &str) -> String {
    serialize_response(CoverCommandResponse {
        covers: None,
        cover: None,
        deleted: None,
        error: Some(code.to_owned()),
    })
}

fn serialize_response(response: CoverCommandResponse) -> String {
    serde_json::to_string(&response)
        .unwrap_or_else(|_| r#"{"error":"REGION_COVER_STORAGE_FAILED"}"#.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_utf8_utf16le_and_binary_cover_files() {
        let utf8 = b"# comment\nrepeat=2\nquic_probes=3\n0:deadbeef\n50ms 01020304\n25 aabbccdd\n00 11 22 33\n";
        let parsed = parse_cover_bytes("C:\\secret\\path\\probe.hex", utf8).unwrap();
        assert_eq!(parsed.display_name, "probe.hex");
        assert_eq!(parsed.repeat, 2);
        assert_eq!(parsed.quic_probes, 3);
        assert_eq!(parsed.packets.len(), 4);
        assert_eq!(parsed.packets[0].delta_ms, 0);
        assert_eq!(parsed.packets[0].payload, vec![0xde, 0xad, 0xbe, 0xef]);
        assert_eq!(parsed.packets[1].delta_ms, 50);
        assert_eq!(parsed.packets[1].payload, vec![1, 2, 3, 4]);
        assert_eq!(parsed.packets[2].delta_ms, 25);
        assert_eq!(parsed.packets[2].payload, vec![0xaa, 0xbb, 0xcc, 0xdd]);
        assert_eq!(parsed.packets[3].delta_ms, 0);
        assert_eq!(parsed.packets[3].payload, vec![0x00, 0x11, 0x22, 0x33]);

        // PowerShell UTF-16LE with BOM and without BOM.
        let mut utf16 = vec![0xFF, 0xFE];
        for unit in "repeat=1\r\n10:cafe\r\n".encode_utf16() {
            utf16.extend_from_slice(&unit.to_le_bytes());
        }
        let parsed_bom = parse_cover_bytes("ps.hex", &utf16).unwrap();
        assert_eq!(parsed_bom.packets.len(), 1);
        assert_eq!(parsed_bom.packets[0].payload, vec![0xca, 0xfe]);
        let parsed_nobom = parse_cover_bytes("ps.hex", &utf16[2..]).unwrap();
        assert_eq!(parsed_nobom.packets[0].payload, vec![0xca, 0xfe]);

        // Raw binary single packet.
        let bin = parse_cover_bytes("/tmp/raw.bin", &[0x12, 0x34, 0x56]).unwrap();
        assert_eq!(bin.display_name, "raw.bin");
        assert_eq!(bin.packets.len(), 1);
        assert_eq!(bin.packets[0].payload, vec![0x12, 0x34, 0x56]);
    }

    #[test]
    fn enforces_size_packet_duration_and_syntax_bounds() {
        assert_eq!(
            parse_cover_bytes("a.hex", b"").err(),
            Some(CoverError::Empty)
        );
        assert_eq!(
            parse_cover_bytes("a.hex", &vec![b'a'; MAX_COVER_FILE_BYTES + 1]).err(),
            Some(CoverError::TooLarge)
        );
        assert_eq!(
            parse_cover_bytes("a.bin", &vec![0u8; MAX_COVER_PACKET_BYTES + 1]).err(),
            Some(CoverError::PacketTooLarge)
        );
        assert_eq!(
            parse_cover_bytes("a.hex", b"repeat=11\naabb\n").err(),
            Some(CoverError::InvalidParameter)
        );
        assert_eq!(
            parse_cover_bytes("a.hex", b"quic_probes=17\naabb\n").err(),
            Some(CoverError::InvalidParameter)
        );
        assert_eq!(
            parse_cover_bytes("a.hex", b"repeat=3\n2000:aabb\n").err(),
            Some(CoverError::DurationTooLong)
        );
        assert_eq!(
            parse_cover_bytes("a.hex", b"abc\n").err(),
            Some(CoverError::InvalidFormat)
        );
        let too_many = "aabb\n".repeat(MAX_COVER_PACKETS + 1);
        assert_eq!(
            parse_cover_bytes("a.hex", too_many.as_bytes()).err(),
            Some(CoverError::TooManyPackets)
        );
    }

    #[test]
    fn store_roundtrips_enforces_limit_and_clears_all() {
        let dir = tempfile::tempdir().unwrap();
        let store = RegionCoverStore::new(dir.path());
        assert!(store.list().unwrap().is_empty());

        let meta = store
            .import("sample.hex", b"repeat=2\n10:deadbeef\n")
            .unwrap();
        assert_eq!(meta.packet_count, 1);
        assert_eq!(meta.total_bytes, 4);
        assert_eq!(meta.duration_ms, 20);
        let loaded = store.load(meta.id).unwrap();
        assert_eq!(loaded.packets[0].payload, vec![0xde, 0xad, 0xbe, 0xef]);
        assert!(!format!("{loaded:?}").contains("deadbeef"));

        let (resp, deleted) = handle_cover_command(
            &store,
            &format!(r#"{{"action":"delete","id":"{}"}}"#, meta.id),
            &[],
        );
        assert_eq!(deleted, Some(meta.id));
        assert!(resp.contains(r#""deleted":true"#));
        assert!(store.load(meta.id).is_err());

        for i in 0..MAX_STORED_COVERS {
            store.import(&format!("c{i}.hex"), b"aabb\n").unwrap();
        }
        assert_eq!(
            store.import("overflow.hex", b"aabb\n").err(),
            Some(CoverError::StoreLimitReached)
        );
        store.clear_all().unwrap();
        assert!(store.list().unwrap().is_empty());
        assert!(!store.root().exists());
    }
}
