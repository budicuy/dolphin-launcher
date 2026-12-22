//! Official Gryphline launcher API resolution and runtime synchronization for
//! Arknights: Endfield (`Games.exe` extracted via HTTP Range from the official
//! GRYPHLINK ZIP package + embedded `dolphin-endfield-bridge.exe`).

use std::io::{Cursor, Read, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use dolphin_domain::BackendError;
use dolphin_win32_bridges::endfield::{
    BRIDGE_EXE_NAME, bridge_exe_sha256, bridge_exe_size, materialize_bridge_exe,
};
use flate2::Crc;
use flate2::read::DeflateDecoder;
use sha2::{Digest, Sha256};

/// Official Gryphline Global PC launcher manifest endpoint (dynamic auto-update API).
pub const DEFAULT_HGSHIM_MANIFEST_URL: &str =
    "https://launcher.gryphline.com/api/launcher/get_latest?appcode=TiaytKBUIEdoEwRT&channel=6&sub_channel=6";
pub const ENDFIELD_GAMES_EXE_NAME: &str = "Games.exe";
pub const ENDFIELD_BRIDGE_EXE_NAME: &str = BRIDGE_EXE_NAME;
pub const ENDFIELD_STAMP_FILENAME: &str = ".endfield-launcher-version.json";
/// Safe upper bound for extracted `Games.exe` (64 MiB).
pub const MAX_GAMES_EXE_DOWNLOAD_BYTES: u64 = 64 * 1024 * 1024;
/// Safe upper bound for the official launcher ZIP package (512 MiB).
pub const MAX_LAUNCHER_ZIP_PACKAGE_BYTES: u64 = 512 * 1024 * 1024;
/// Safe upper bound for ZIP Central Directory metadata read (8 MiB).
const MAX_ZIP_CENTRAL_DIR_BYTES: u64 = 8 * 1024 * 1024;
/// Tail window read to locate the ZIP End of Central Directory (64 KiB).
const ZIP_EOCD_TAIL_BYTES: u64 = 65_536;

const MANIFEST_TOTAL_TIMEOUT: Duration = Duration::from_secs(15);
const RANGE_META_TIMEOUT: Duration = Duration::from_secs(20);
const DOWNLOAD_CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_CHUNK_TIMEOUT: Duration = Duration::from_secs(30);

static PART_FILE_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndfieldRuntimeSources {
    pub hgshim_manifest_url: String,
}

impl Default for EndfieldRuntimeSources {
    fn default() -> Self {
        Self {
            hgshim_manifest_url: DEFAULT_HGSHIM_MANIFEST_URL.to_string(),
        }
    }
}

/// Resolved official Gryphline launcher package manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HgShimManifest {
    pub version: String,
    pub zip_package_url: String,
    pub zip_package_size: u64,
    pub zip_md5: String,
}

/// Metadata for the `Games.exe` entry located inside the official launcher ZIP Central Directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZipGamesExeEntry {
    pub local_header_offset: u64,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub crc32: u32,
    pub compression_method: u16,
}

/// Local stamp metadata stored at `<runtime_dir>/.endfield-launcher-version.json`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EndfieldRuntimeStamp {
    pub hgshim_version: String,
    pub games_exe_sha256: String,
    pub games_exe_size: u64,
    pub bridge_exe_sha256: String,
    pub bridge_exe_size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndfieldRuntimeSyncReport {
    pub hgshim_version: String,
    pub games_exe_downloaded: bool,
    pub bridge_exe_updated: bool,
    pub bytes_downloaded: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EndfieldRuntimeSyncOutcome {
    Completed(EndfieldRuntimeSyncReport),
    Interrupted,
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum StringOrU64 {
    U64(u64),
    Str(String),
}

impl StringOrU64 {
    fn parse_u64(&self) -> Result<u64, BackendError> {
        match self {
            Self::U64(v) => Ok(*v),
            Self::Str(s) => s.trim().parse::<u64>().map_err(|err| {
                BackendError::Validation(format!(
                    "Invalid numeric package_size '{s}' in Gryphline launcher manifest: {err}"
                ))
            }),
        }
    }
}

#[derive(serde::Deserialize)]
struct GryphlineLauncherManifestResponse {
    version: String,
    zip_package_url: String,
    #[serde(default)]
    md5: String,
    package_size: StringOrU64,
}

struct PartFileGuard {
    path: PathBuf,
    armed: bool,
}

impl PartFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for PartFileGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn validate_runtime_url(url: &str, label: &str) -> Result<reqwest::Url, BackendError> {
    let parsed = reqwest::Url::parse(url).map_err(|err| {
        BackendError::Validation(format!("Invalid {label} URL '{url}': {err}"))
    })?;
    let host = parsed
        .host_str()
        .filter(|h| !h.is_empty())
        .ok_or_else(|| {
            BackendError::Validation(format!("{label} URL '{url}' must contain a non-empty host"))
        })?;

    match parsed.scheme() {
        "https" => Ok(parsed),
        "http" => {
            let is_loopback = host.eq_ignore_ascii_case("localhost")
                || host
                    .trim_start_matches('[')
                    .trim_end_matches(']')
                    .parse::<IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback());
            if is_loopback {
                Ok(parsed)
            } else {
                Err(BackendError::Validation(format!(
                    "{label} URL '{url}' uses insecure http:// for non-loopback host '{host}'"
                )))
            }
        }
        scheme => Err(BackendError::Validation(format!(
            "{label} URL '{url}' uses unsupported scheme '{scheme}'"
        ))),
    }
}

/// Fast offline readiness check used on **Play**. Remains backward-compatible with
/// existing `.endfield-launcher-version.json` stamps so existing installs launch offline.
pub fn is_endfield_runtime_ready(runtime_dir: &Path) -> bool {
    let games_path = runtime_dir.join(ENDFIELD_GAMES_EXE_NAME);
    let bridge_path = runtime_dir.join(ENDFIELD_BRIDGE_EXE_NAME);
    let stamp_path = runtime_dir.join(ENDFIELD_STAMP_FILENAME);

    let Ok(games_meta) = std::fs::metadata(&games_path) else {
        return false;
    };
    if !games_meta.is_file() {
        return false;
    }

    let Ok(bridge_meta) = std::fs::metadata(&bridge_path) else {
        return false;
    };
    if !bridge_meta.is_file() {
        return false;
    }

    let Ok(stamp_raw) = std::fs::read_to_string(&stamp_path) else {
        return false;
    };
    let Ok(stamp) = serde_json::from_str::<EndfieldRuntimeStamp>(&stamp_raw) else {
        return false;
    };

    if stamp.hgshim_version.trim().is_empty()
        || !is_valid_sha256_hex(&stamp.games_exe_sha256)
        || stamp.games_exe_size == 0
        || stamp.games_exe_size != games_meta.len()
    {
        return false;
    }

    stamp
        .bridge_exe_sha256
        .eq_ignore_ascii_case(bridge_exe_sha256())
        && stamp.bridge_exe_size == bridge_exe_size()
        && stamp.bridge_exe_size == bridge_meta.len()
}

/// Parses the official Gryphline launcher `get_latest` JSON payload.
pub fn parse_hgshim_manifest(raw_json: &str) -> Result<HgShimManifest, BackendError> {
    let parsed: GryphlineLauncherManifestResponse =
        serde_json::from_str(raw_json).map_err(|err| {
            BackendError::Validation(format!(
                "Failed to parse Gryphline launcher manifest JSON: {err}"
            ))
        })?;

    let version = parsed.version.trim().to_string();
    if version.is_empty() {
        return Err(BackendError::Validation(
            "Gryphline launcher manifest version is empty".to_string(),
        ));
    }

    let zip_package_url = parsed.zip_package_url.trim().to_string();
    validate_runtime_url(&zip_package_url, "Gryphline launcher zip_package_url")?;

    let zip_package_size = parsed.package_size.parse_u64()?;
    if zip_package_size == 0 || zip_package_size > MAX_LAUNCHER_ZIP_PACKAGE_BYTES {
        return Err(BackendError::Validation(format!(
            "Gryphline launcher package_size {zip_package_size} is out of bounds (1..={MAX_LAUNCHER_ZIP_PACKAGE_BYTES})"
        )));
    }

    let zip_md5 = parsed.md5.trim().to_ascii_lowercase();
    if !zip_md5.is_empty()
        && (zip_md5.len() != 32 || !zip_md5.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(BackendError::Validation(format!(
            "Gryphline launcher manifest md5 '{zip_md5}' is not a valid 32-char hex MD5"
        )));
    }

    Ok(HgShimManifest {
        version,
        zip_package_url,
        zip_package_size,
        zip_md5,
    })
}

pub async fn resolve_hgshim_manifest(
    http: &reqwest::Client,
    manifest_url: &str,
) -> Result<HgShimManifest, BackendError> {
    validate_runtime_url(manifest_url, "Gryphline launcher manifest")?;

    let fut = async {
        let resp = http.get(manifest_url).send().await.map_err(|err| {
            BackendError::Network(format!(
                "Failed to fetch Gryphline launcher manifest from {manifest_url}: {err}"
            ))
        })?;

        validate_runtime_url(resp.url().as_str(), "Gryphline launcher manifest final")?;

        if !resp.status().is_success() {
            return Err(BackendError::Network(format!(
                "Gryphline launcher manifest request returned HTTP {}",
                resp.status()
            )));
        }

        let body = resp.text().await.map_err(|err| {
            BackendError::Network(format!(
                "Failed to read Gryphline launcher manifest body: {err}"
            ))
        })?;

        parse_hgshim_manifest(&body)
    };

    tokio::time::timeout(MANIFEST_TOTAL_TIMEOUT, fut)
        .await
        .map_err(|_| {
            BackendError::Network(format!(
                "Timed out after {}s fetching Gryphline launcher manifest from {manifest_url}",
                MANIFEST_TOTAL_TIMEOUT.as_secs()
            ))
        })?
}

fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let slice: [u8; 2] = buf.get(off..off + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(slice))
}

fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let slice: [u8; 4] = buf.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(slice))
}

/// Locates the ZIP End of Central Directory (EOCD) record in `tail_bytes` and returns
/// `(central_dir_offset, central_dir_size)`.
fn parse_zip_eocd(tail_bytes: &[u8], zip_size: u64) -> Result<(u64, u64), BackendError> {
    if tail_bytes.len() < 22 {
        return Err(BackendError::Validation(
            "ZIP tail is too small to contain EOCD".to_string(),
        ));
    }
    let eocd_pos = (0..=tail_bytes.len() - 22)
        .rev()
        .find(|&i| &tail_bytes[i..i + 4] == b"PK\x05\x06")
        .ok_or_else(|| {
            BackendError::Validation("ZIP End of Central Directory signature not found".to_string())
        })?;

    let cd_size = u64::from(read_u32_le(tail_bytes, eocd_pos + 12).ok_or_else(|| {
        BackendError::Validation("Truncated ZIP EOCD central directory size".to_string())
    })?);
    let cd_offset = u64::from(read_u32_le(tail_bytes, eocd_pos + 16).ok_or_else(|| {
        BackendError::Validation("Truncated ZIP EOCD central directory offset".to_string())
    })?);

    if cd_size == 0 || cd_size > MAX_ZIP_CENTRAL_DIR_BYTES {
        return Err(BackendError::Validation(format!(
            "ZIP Central Directory size {cd_size} is out of bounds (1..={MAX_ZIP_CENTRAL_DIR_BYTES})"
        )));
    }
    if cd_offset.saturating_add(cd_size) > zip_size {
        return Err(BackendError::Validation(format!(
            "ZIP Central Directory range {cd_offset}..{} exceeds package size {zip_size}",
            cd_offset.saturating_add(cd_size)
        )));
    }

    Ok((cd_offset, cd_size))
}

fn is_games_exe_zip_entry(entry_name: &str) -> bool {
    if entry_name.contains("..") || entry_name.starts_with('/') || entry_name.starts_with('\\') {
        return false;
    }
    entry_name
        .rsplit(['/', '\\'])
        .next()
        .is_some_and(|base| base.eq_ignore_ascii_case(ENDFIELD_GAMES_EXE_NAME))
}

/// Scans a ZIP Central Directory buffer for `Games.exe`.
fn find_games_exe_in_central_dir(
    cd_bytes: &[u8],
    zip_size: u64,
) -> Result<ZipGamesExeEntry, BackendError> {
    let mut pos = 0usize;
    while pos < cd_bytes.len() {
        if pos + 46 > cd_bytes.len() || &cd_bytes[pos..pos + 4] != b"PK\x01\x02" {
            return Err(BackendError::Validation(
                "Corrupt ZIP Central Directory header".to_string(),
            ));
        }
        let compression_method = read_u16_le(cd_bytes, pos + 10).unwrap_or(0);
        let crc32 = read_u32_le(cd_bytes, pos + 16).unwrap_or(0);
        let compressed_size = u64::from(read_u32_le(cd_bytes, pos + 20).unwrap_or(0));
        let uncompressed_size = u64::from(read_u32_le(cd_bytes, pos + 24).unwrap_or(0));
        let name_len = usize::from(read_u16_le(cd_bytes, pos + 28).unwrap_or(0));
        let extra_len = usize::from(read_u16_le(cd_bytes, pos + 30).unwrap_or(0));
        let comment_len = usize::from(read_u16_le(cd_bytes, pos + 32).unwrap_or(0));
        let local_header_offset = u64::from(read_u32_le(cd_bytes, pos + 42).unwrap_or(0));

        let next_pos = pos
            .saturating_add(46)
            .saturating_add(name_len)
            .saturating_add(extra_len)
            .saturating_add(comment_len);
        if next_pos > cd_bytes.len() {
            return Err(BackendError::Validation(
                "Truncated ZIP Central Directory entry".to_string(),
            ));
        }

        let name = std::str::from_utf8(&cd_bytes[pos + 46..pos + 46 + name_len])
            .unwrap_or_default();
        if is_games_exe_zip_entry(name) {
            if compression_method != 0 && compression_method != 8 {
                return Err(BackendError::Validation(format!(
                    "Unsupported ZIP compression method {compression_method} for {name}"
                )));
            }
            if uncompressed_size == 0 || uncompressed_size > MAX_GAMES_EXE_DOWNLOAD_BYTES {
                return Err(BackendError::Validation(format!(
                    "Games.exe uncompressed size {uncompressed_size} is out of bounds (1..={MAX_GAMES_EXE_DOWNLOAD_BYTES})"
                )));
            }
            if compressed_size == 0
                || compressed_size > MAX_GAMES_EXE_DOWNLOAD_BYTES
                || local_header_offset.saturating_add(30).saturating_add(compressed_size) > zip_size
            {
                return Err(BackendError::Validation(format!(
                    "Games.exe compressed range is out of bounds for ZIP size {zip_size}"
                )));
            }
            return Ok(ZipGamesExeEntry {
                local_header_offset,
                compressed_size,
                uncompressed_size,
                crc32,
                compression_method,
            });
        }
        pos = next_pos;
    }

    Err(BackendError::Validation(format!(
        "Official Gryphline launcher ZIP does not contain {ENDFIELD_GAMES_EXE_NAME}"
    )))
}

enum RangeFetchResult {
    Partial(Vec<u8>),
    FullNotSupported,
}

async fn fetch_http_range_bytes(
    http: &reqwest::Client,
    url: &str,
    start: u64,
    end_inclusive: u64,
    max_bytes: u64,
    label: &str,
) -> Result<RangeFetchResult, BackendError> {
    validate_runtime_url(url, label)?;
    let expected_len = end_inclusive
        .checked_sub(start)
        .and_then(|d| d.checked_add(1))
        .ok_or_else(|| BackendError::Validation(format!("Invalid HTTP Range for {label}")))?;
    if expected_len > max_bytes {
        return Err(BackendError::Validation(format!(
            "Requested range length {expected_len} for {label} exceeds max {max_bytes}"
        )));
    }

    let range_header = format!("bytes={start}-{end_inclusive}");
    let fut = async {
        let resp = http
            .get(url)
            .header(reqwest::header::RANGE, &range_header)
            .send()
            .await
            .map_err(|err| {
                BackendError::Network(format!("Failed to fetch {label} from {url}: {err}"))
            })?;

        validate_runtime_url(resp.url().as_str(), &format!("{label} final"))?;

        if resp.status() == reqwest::StatusCode::OK {
            return Ok(RangeFetchResult::FullNotSupported);
        }
        if resp.status() != reqwest::StatusCode::PARTIAL_CONTENT {
            return Err(BackendError::Network(format!(
                "{label} range request returned HTTP {}",
                resp.status()
            )));
        }

        let bytes = resp.bytes().await.map_err(|err| {
            BackendError::Network(format!("Failed to read {label} range body: {err}"))
        })?;
        if bytes.len() as u64 > max_bytes {
            return Err(BackendError::Validation(format!(
                "{label} response size {} exceeds max {max_bytes}",
                bytes.len()
            )));
        }
        Ok(RangeFetchResult::Partial(bytes.to_vec()))
    };

    tokio::time::timeout(RANGE_META_TIMEOUT, fut)
        .await
        .map_err(|_| {
            BackendError::Network(format!(
                "Timed out after {}s fetching {label} from {url}",
                RANGE_META_TIMEOUT.as_secs()
            ))
        })?
}

async fn resolve_games_exe_zip_entry(
    http: &reqwest::Client,
    manifest: &HgShimManifest,
) -> Result<Option<ZipGamesExeEntry>, BackendError> {
    let tail_len = manifest.zip_package_size.min(ZIP_EOCD_TAIL_BYTES);
    let tail_start = manifest.zip_package_size - tail_len;
    let tail_end = manifest.zip_package_size - 1;

    let tail_bytes = match fetch_http_range_bytes(
        http,
        &manifest.zip_package_url,
        tail_start,
        tail_end,
        ZIP_EOCD_TAIL_BYTES,
        "ZIP EOCD",
    )
    .await?
    {
        RangeFetchResult::Partial(bytes) => bytes,
        RangeFetchResult::FullNotSupported => return Ok(None),
    };

    let (cd_offset, cd_size) = parse_zip_eocd(&tail_bytes, manifest.zip_package_size)?;
    let cd_end = cd_offset + cd_size - 1;

    let cd_bytes = match fetch_http_range_bytes(
        http,
        &manifest.zip_package_url,
        cd_offset,
        cd_end,
        MAX_ZIP_CENTRAL_DIR_BYTES,
        "ZIP Central Directory",
    )
    .await?
    {
        RangeFetchResult::Partial(bytes) => bytes,
        RangeFetchResult::FullNotSupported => return Ok(None),
    };

    let entry = find_games_exe_in_central_dir(&cd_bytes, manifest.zip_package_size)?;
    Ok(Some(entry))
}

fn crc32_and_sha256_file_blocking(path: &Path) -> Result<(u32, String, u64), BackendError> {
    let mut file = std::fs::File::open(path).map_err(|err| {
        BackendError::Io(format!("Failed to open {} for hashing: {err}", path.display()))
    })?;
    let mut crc = Crc::new();
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|err| {
            BackendError::Io(format!("Failed to read {} for hashing: {err}", path.display()))
        })?;
        if n == 0 {
            break;
        }
        crc.update(&buf[..n]);
        hasher.update(&buf[..n]);
        total = total.saturating_add(n as u64);
    }
    Ok((crc.sum(), hex::encode(hasher.finalize()), total))
}

fn write_stamp_blocking(runtime_dir: &Path, stamp: &EndfieldRuntimeStamp) -> Result<(), BackendError> {
    let stamp_path = runtime_dir.join(ENDFIELD_STAMP_FILENAME);
    let json = serde_json::to_vec_pretty(stamp).map_err(|err| {
        BackendError::Io(format!("Failed to serialize Endfield runtime stamp: {err}"))
    })?;
    dolphin_storage::atomic_write_bytes(&stamp_path, &json).map_err(|err| {
        BackendError::Io(format!(
            "Failed to write Endfield runtime stamp at {}: {err}",
            stamp_path.display()
        ))
    })
}

fn check_partial_fast_skip_blocking(runtime_dir: &Path) -> Option<EndfieldRuntimeStamp> {
    let games_path = runtime_dir.join(ENDFIELD_GAMES_EXE_NAME);
    let stamp_path = runtime_dir.join(ENDFIELD_STAMP_FILENAME);
    let games_meta = std::fs::metadata(&games_path).ok()?;
    if !games_meta.is_file() || games_meta.len() == 0 {
        return None;
    }
    let stamp_raw = std::fs::read_to_string(&stamp_path).ok()?;
    let stamp: EndfieldRuntimeStamp = serde_json::from_str(&stamp_raw).ok()?;
    if stamp.hgshim_version.trim().is_empty()
        || !is_valid_sha256_hex(&stamp.games_exe_sha256)
        || stamp.games_exe_size != games_meta.len()
    {
        return None;
    }
    Some(stamp)
}

fn decompress_and_write_games_exe_blocking(
    compressed: Vec<u8>,
    entry: ZipGamesExeEntry,
    part_path: PathBuf,
    final_path: PathBuf,
) -> Result<String, BackendError> {
    let mut file = std::fs::File::create(&part_path).map_err(|err| {
        BackendError::Io(format!(
            "Failed to create temporary part file {}: {err}",
            part_path.display()
        ))
    })?;

    let mut crc = Crc::new();
    let mut hasher = Sha256::new();
    let mut total_written = 0u64;

    let mut copy_from = |reader: &mut dyn Read| -> Result<(), BackendError> {
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = reader.read(&mut buf).map_err(|err| {
                BackendError::Validation(format!("Failed to decompress Games.exe entry: {err}"))
            })?;
            if n == 0 {
                break;
            }
            total_written = total_written.saturating_add(n as u64);
            if total_written > entry.uncompressed_size
                || total_written > MAX_GAMES_EXE_DOWNLOAD_BYTES
            {
                return Err(BackendError::Validation(format!(
                    "Games.exe decompressed size exceeded expected {} bytes",
                    entry.uncompressed_size
                )));
            }
            crc.update(&buf[..n]);
            hasher.update(&buf[..n]);
            file.write_all(&buf[..n]).map_err(|err| {
                BackendError::Io(format!("Failed to write Games.exe part file: {err}"))
            })?;
        }
        Ok(())
    };

    match entry.compression_method {
        0 => {
            let mut cursor = Cursor::new(compressed);
            copy_from(&mut cursor)?;
        }
        8 => {
            let mut decoder = DeflateDecoder::new(Cursor::new(compressed));
            copy_from(&mut decoder)?;
        }
        other => {
            return Err(BackendError::Validation(format!(
                "Unsupported ZIP compression method {other} for Games.exe"
            )));
        }
    }

    if total_written != entry.uncompressed_size {
        return Err(BackendError::Validation(format!(
            "Games.exe size mismatch: expected {} bytes, got {total_written} bytes",
            entry.uncompressed_size
        )));
    }

    let actual_crc = crc.sum();
    if actual_crc != entry.crc32 {
        return Err(BackendError::Validation(format!(
            "Games.exe CRC32 mismatch: expected {:08x}, got {:08x}",
            entry.crc32, actual_crc
        )));
    }

    file.flush().map_err(|err| {
        BackendError::Io(format!("Failed to flush Games.exe part file: {err}"))
    })?;
    file.sync_all().map_err(|err| {
        BackendError::Io(format!("Failed to sync Games.exe part file: {err}"))
    })?;
    drop(file);

    std::fs::rename(&part_path, &final_path).map_err(|err| {
        BackendError::Io(format!(
            "Failed to rename {} to {}: {err}",
            part_path.display(),
            final_path.display()
        ))
    })?;

    Ok(hex::encode(hasher.finalize()))
}

fn extract_games_exe_from_full_zip_blocking(
    zip_path: PathBuf,
    part_path: PathBuf,
    final_path: PathBuf,
) -> Result<(String, u64), BackendError> {
    let zip_file = std::fs::File::open(&zip_path).map_err(|err| {
        BackendError::Io(format!("Failed to open downloaded ZIP {}: {err}", zip_path.display()))
    })?;
    let mut archive = zip::ZipArchive::new(zip_file).map_err(|err| {
        BackendError::Validation(format!("Failed to open official launcher ZIP archive: {err}"))
    })?;

    let target_idx = (0..archive.len())
        .find(|&i| {
            archive
                .by_index(i)
                .ok()
                .is_some_and(|e| e.name().is_ok_and(|name| is_games_exe_zip_entry(&name)))
        })
        .ok_or_else(|| {
            BackendError::Validation(format!(
                "Official launcher ZIP archive does not contain {ENDFIELD_GAMES_EXE_NAME}"
            ))
        })?;

    let mut entry = archive.by_index(target_idx).map_err(|err| {
        BackendError::Validation(format!("Failed to read Games.exe from ZIP archive: {err}"))
    })?;
    let expected_size = entry.size();
    let expected_crc = entry.crc32();
    if expected_size == 0 || expected_size > MAX_GAMES_EXE_DOWNLOAD_BYTES {
        return Err(BackendError::Validation(format!(
            "Games.exe size {expected_size} in ZIP is out of bounds (1..={MAX_GAMES_EXE_DOWNLOAD_BYTES})"
        )));
    }

    let mut out = std::fs::File::create(&part_path).map_err(|err| {
        BackendError::Io(format!(
            "Failed to create Games.exe part file {}: {err}",
            part_path.display()
        ))
    })?;
    let mut crc = Crc::new();
    let mut hasher = Sha256::new();
    let mut total_written = 0u64;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = entry.read(&mut buf).map_err(|err| {
            BackendError::Validation(format!("Failed to extract Games.exe from ZIP: {err}"))
        })?;
        if n == 0 {
            break;
        }
        total_written = total_written.saturating_add(n as u64);
        if total_written > expected_size || total_written > MAX_GAMES_EXE_DOWNLOAD_BYTES {
            return Err(BackendError::Validation(format!(
                "Extracted Games.exe exceeded expected size {expected_size}"
            )));
        }
        crc.update(&buf[..n]);
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(|err| {
            BackendError::Io(format!("Failed to write extracted Games.exe: {err}"))
        })?;
    }

    if total_written != expected_size {
        return Err(BackendError::Validation(format!(
            "Extracted Games.exe size mismatch: expected {expected_size}, got {total_written}"
        )));
    }
    if crc.sum() != expected_crc {
        return Err(BackendError::Validation(format!(
            "Extracted Games.exe CRC32 mismatch: expected {:08x}, got {:08x}",
            expected_crc,
            crc.sum()
        )));
    }

    out.flush()
        .map_err(|err| BackendError::Io(format!("Failed to flush Games.exe: {err}")))?;
    out.sync_all()
        .map_err(|err| BackendError::Io(format!("Failed to sync Games.exe: {err}")))?;
    drop(out);

    std::fs::rename(&part_path, &final_path).map_err(|err| {
        BackendError::Io(format!(
            "Failed to rename {} to {}: {err}",
            part_path.display(),
            final_path.display()
        ))
    })?;

    Ok((hex::encode(hasher.finalize()), total_written))
}

async fn download_games_exe_via_range<FStop, FProgress>(
    http: &reqwest::Client,
    runtime_dir: &Path,
    manifest: &HgShimManifest,
    entry: ZipGamesExeEntry,
    should_stop: &FStop,
    on_progress: &mut FProgress,
) -> Result<Option<(String, u64, u64)>, BackendError>
where
    FStop: Fn() -> bool,
    FProgress: FnMut(u64, u64),
{
    if should_stop() {
        return Ok(None);
    }

    // 1. Read 30-byte Local File Header to compute exact compressed payload offset.
    let lfh_bytes = match fetch_http_range_bytes(
        http,
        &manifest.zip_package_url,
        entry.local_header_offset,
        entry.local_header_offset + 29,
        64,
        "ZIP Local File Header",
    )
    .await?
    {
        RangeFetchResult::Partial(bytes) => bytes,
        RangeFetchResult::FullNotSupported => {
            return Err(BackendError::Network(
                "Server stopped honoring HTTP Range on Local File Header".to_string(),
            ));
        }
    };

    if lfh_bytes.len() < 30 || &lfh_bytes[0..4] != b"PK\x03\x04" {
        return Err(BackendError::Validation(
            "Invalid ZIP Local File Header signature for Games.exe".to_string(),
        ));
    }
    let name_len = u64::from(read_u16_le(&lfh_bytes, 26).unwrap_or(0));
    let extra_len = u64::from(read_u16_le(&lfh_bytes, 28).unwrap_or(0));
    let data_start = entry
        .local_header_offset
        .saturating_add(30)
        .saturating_add(name_len)
        .saturating_add(extra_len);
    let data_end = data_start
        .saturating_add(entry.compressed_size)
        .saturating_sub(1);
    if data_end >= manifest.zip_package_size {
        return Err(BackendError::Validation(
            "ZIP Local File Header data range exceeds package size".to_string(),
        ));
    }

    // 2. Stream only the compressed Games.exe byte range (~13 MB).
    let range_header = format!("bytes={data_start}-{data_end}");
    let mut resp = tokio::time::timeout(
        DOWNLOAD_CONNECT_TIMEOUT,
        http.get(&manifest.zip_package_url)
            .header(reqwest::header::RANGE, &range_header)
            .send(),
    )
    .await
    .map_err(|_| {
        BackendError::Network(format!(
            "Timed out after {}s connecting to {}",
            DOWNLOAD_CONNECT_TIMEOUT.as_secs(),
            manifest.zip_package_url
        ))
    })?
    .map_err(|err| {
        BackendError::Network(format!(
            "Failed to download Games.exe range from {}: {err}",
            manifest.zip_package_url
        ))
    })?;

    validate_runtime_url(resp.url().as_str(), "Gryphline launcher ZIP final")?;

    if resp.status() != reqwest::StatusCode::PARTIAL_CONTENT {
        return Err(BackendError::Network(format!(
            "Games.exe range download returned HTTP {} (expected 206)",
            resp.status()
        )));
    }

    let mut compressed = Vec::with_capacity(entry.compressed_size as usize);
    let mut downloaded = 0u64;

    loop {
        if should_stop() {
            return Ok(None);
        }

        let maybe_chunk = tokio::time::timeout(DOWNLOAD_CHUNK_TIMEOUT, resp.chunk())
            .await
            .map_err(|_| {
                BackendError::Network(format!(
                    "Timed out after {}s reading Games.exe stream chunk",
                    DOWNLOAD_CHUNK_TIMEOUT.as_secs()
                ))
            })?
            .map_err(|err| {
                BackendError::Network(format!("Error reading Games.exe stream: {err}"))
            })?;

        let Some(chunk) = maybe_chunk else {
            break;
        };

        downloaded = downloaded.saturating_add(chunk.len() as u64);
        if downloaded > entry.compressed_size || downloaded > MAX_GAMES_EXE_DOWNLOAD_BYTES {
            return Err(BackendError::Validation(format!(
                "Games.exe compressed stream exceeded expected {} bytes (received {downloaded})",
                entry.compressed_size
            )));
        }

        compressed.extend_from_slice(&chunk);
        on_progress(downloaded, entry.compressed_size);
    }

    if downloaded != entry.compressed_size {
        return Err(BackendError::Validation(format!(
            "Games.exe compressed range truncated: expected {} bytes, got {downloaded}",
            entry.compressed_size
        )));
    }

    let seq = PART_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let part_path = runtime_dir.join(format!(
        "{}.{}-{seq}.part",
        ENDFIELD_GAMES_EXE_NAME,
        std::process::id()
    ));
    let mut part_guard = PartFileGuard::new(part_path.clone());
    let final_path = runtime_dir.join(ENDFIELD_GAMES_EXE_NAME);

    let sha256 = tokio::task::spawn_blocking(move || {
        decompress_and_write_games_exe_blocking(compressed, entry, part_path, final_path)
    })
    .await
    .map_err(|err| BackendError::Io(format!("Games.exe extraction task failed: {err}")))??;

    part_guard.disarm();
    Ok(Some((sha256, entry.uncompressed_size, downloaded)))
}

async fn download_games_exe_via_full_zip_fallback<FStop, FProgress>(
    http: &reqwest::Client,
    runtime_dir: &Path,
    manifest: &HgShimManifest,
    should_stop: &FStop,
    on_progress: &mut FProgress,
) -> Result<Option<(String, u64, u64)>, BackendError>
where
    FStop: Fn() -> bool,
    FProgress: FnMut(u64, u64),
{
    if should_stop() {
        return Ok(None);
    }

    let mut resp = tokio::time::timeout(
        DOWNLOAD_CONNECT_TIMEOUT,
        http.get(&manifest.zip_package_url).send(),
    )
    .await
    .map_err(|_| {
        BackendError::Network(format!(
            "Timed out after {}s connecting to {}",
            DOWNLOAD_CONNECT_TIMEOUT.as_secs(),
            manifest.zip_package_url
        ))
    })?
    .map_err(|err| {
        BackendError::Network(format!(
            "Failed to download {}: {err}",
            manifest.zip_package_url
        ))
    })?;

    validate_runtime_url(resp.url().as_str(), "Gryphline launcher ZIP final")?;

    if !resp.status().is_success() {
        return Err(BackendError::Network(format!(
            "Gryphline launcher ZIP download returned HTTP {}",
            resp.status()
        )));
    }

    if let Some(content_len) = resp.content_length()
        && content_len > MAX_LAUNCHER_ZIP_PACKAGE_BYTES
    {
        return Err(BackendError::Validation(format!(
            "Launcher ZIP Content-Length {content_len} exceeds max {MAX_LAUNCHER_ZIP_PACKAGE_BYTES}"
        )));
    }

    let seq = PART_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let zip_part_path = runtime_dir.join(format!("launcher-pkg.{}-{seq}.zip.part", std::process::id()));
    let _zip_guard = PartFileGuard::new(zip_part_path.clone());

    let create_zip_path = zip_part_path.clone();
    let mut zip_file = tokio::task::spawn_blocking(move || {
        std::fs::File::create(&create_zip_path).map_err(|err| {
            BackendError::Io(format!(
                "Failed to create temp ZIP file {}: {err}",
                create_zip_path.display()
            ))
        })
    })
    .await
    .map_err(|err| BackendError::Io(format!("Temp ZIP creation task failed: {err}")))??;

    let mut total_downloaded = 0u64;
    loop {
        if should_stop() {
            drop(zip_file);
            return Ok(None);
        }

        let maybe_chunk = tokio::time::timeout(DOWNLOAD_CHUNK_TIMEOUT, resp.chunk())
            .await
            .map_err(|_| {
                BackendError::Network(format!(
                    "Timed out after {}s reading launcher ZIP chunk",
                    DOWNLOAD_CHUNK_TIMEOUT.as_secs()
                ))
            })?
            .map_err(|err| {
                BackendError::Network(format!("Error reading launcher ZIP stream: {err}"))
            })?;

        let Some(chunk) = maybe_chunk else {
            break;
        };

        total_downloaded = total_downloaded.saturating_add(chunk.len() as u64);
        if total_downloaded > MAX_LAUNCHER_ZIP_PACKAGE_BYTES {
            drop(zip_file);
            return Err(BackendError::Validation(format!(
                "Launcher ZIP stream exceeded max {MAX_LAUNCHER_ZIP_PACKAGE_BYTES} bytes"
            )));
        }

        let chunk_bytes = chunk;
        zip_file = tokio::task::spawn_blocking(move || -> Result<std::fs::File, BackendError> {
            zip_file.write_all(&chunk_bytes).map_err(|err| {
                BackendError::Io(format!("Failed to write launcher ZIP chunk: {err}"))
            })?;
            Ok(zip_file)
        })
        .await
        .map_err(|err| BackendError::Io(format!("ZIP chunk write task failed: {err}")))??;

        on_progress(total_downloaded, manifest.zip_package_size);
    }
    drop(zip_file);

    let seq2 = PART_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let exe_part_path = runtime_dir.join(format!(
        "{}.{}-{seq2}.part",
        ENDFIELD_GAMES_EXE_NAME,
        std::process::id()
    ));
    let mut exe_guard = PartFileGuard::new(exe_part_path.clone());
    let final_path = runtime_dir.join(ENDFIELD_GAMES_EXE_NAME);
    let zip_for_extract = zip_part_path.clone();

    let (sha256, exe_size) = tokio::task::spawn_blocking(move || {
        extract_games_exe_from_full_zip_blocking(zip_for_extract, exe_part_path, final_path)
    })
    .await
    .map_err(|err| BackendError::Io(format!("Full ZIP extract task failed: {err}")))??;

    exe_guard.disarm();
    Ok(Some((sha256, exe_size, total_downloaded)))
}

pub async fn sync_endfield_launcher_runtime<FStop, FProgress>(
    http: &reqwest::Client,
    runtime_dir: &Path,
    sources: &EndfieldRuntimeSources,
    verify_existing_sha256: bool,
    should_stop: FStop,
    mut on_progress: FProgress,
) -> Result<EndfieldRuntimeSyncOutcome, BackendError>
where
    FStop: Fn() -> bool,
    FProgress: FnMut(u64, u64),
{
    if should_stop() {
        return Ok(EndfieldRuntimeSyncOutcome::Interrupted);
    }

    let dir_owned = runtime_dir.to_path_buf();
    let bridge_exe_updated = tokio::task::spawn_blocking(move || -> Result<bool, BackendError> {
        std::fs::create_dir_all(&dir_owned).map_err(|err| {
            BackendError::Io(format!(
                "Failed to create Endfield runtime directory {}: {err}",
                dir_owned.display()
            ))
        })?;
        let (_path, written) = materialize_bridge_exe(&dir_owned)?;
        Ok(written)
    })
    .await
    .map_err(|err| BackendError::Io(format!("Bridge materialization task failed: {err}")))??;

    if should_stop() {
        return Ok(EndfieldRuntimeSyncOutcome::Interrupted);
    }

    // Partial fast-skip path: when not verifying against remote, if Games.exe + stamp
    // are already consistent on disk, skip manifest fetch and download entirely.
    if !verify_existing_sha256 {
        let dir_check = runtime_dir.to_path_buf();
        let existing_stamp =
            tokio::task::spawn_blocking(move || check_partial_fast_skip_blocking(&dir_check))
                .await
                .map_err(|err| BackendError::Io(format!("Fast-skip check task failed: {err}")))?;

        if let Some(prev_stamp) = existing_stamp {
            let updated_stamp = EndfieldRuntimeStamp {
                hgshim_version: prev_stamp.hgshim_version.clone(),
                games_exe_sha256: prev_stamp.games_exe_sha256,
                games_exe_size: prev_stamp.games_exe_size,
                bridge_exe_sha256: bridge_exe_sha256().to_string(),
                bridge_exe_size: bridge_exe_size(),
            };
            let dir_stamp = runtime_dir.to_path_buf();
            tokio::task::spawn_blocking(move || write_stamp_blocking(&dir_stamp, &updated_stamp))
                .await
                .map_err(|err| BackendError::Io(format!("Stamp write task failed: {err}")))??;

            return Ok(EndfieldRuntimeSyncOutcome::Completed(
                EndfieldRuntimeSyncReport {
                    hgshim_version: prev_stamp.hgshim_version,
                    games_exe_downloaded: false,
                    bridge_exe_updated,
                    bytes_downloaded: 0,
                },
            ));
        }
    }

    let manifest = resolve_hgshim_manifest(http, &sources.hgshim_manifest_url).await?;

    if should_stop() {
        return Ok(EndfieldRuntimeSyncOutcome::Interrupted);
    }

    let games_exe_path = runtime_dir.join(ENDFIELD_GAMES_EXE_NAME);
    let zip_entry = resolve_games_exe_zip_entry(http, &manifest).await?;

    let (games_exe_downloaded, games_exe_sha256, games_exe_size, bytes_downloaded) =
        if let Some(entry) = zip_entry {
            // Verify existing local Games.exe against official ZIP Central Directory CRC32 & size.
            let check_path = games_exe_path.clone();
            let existing_match =
                tokio::task::spawn_blocking(move || -> Result<Option<(String, u64)>, BackendError> {
                    let Ok(meta) = std::fs::metadata(&check_path) else {
                        return Ok(None);
                    };
                    if !meta.is_file() || meta.len() != entry.uncompressed_size {
                        return Ok(None);
                    }
                    let (actual_crc, actual_sha, actual_size) =
                        crc32_and_sha256_file_blocking(&check_path)?;
                    if actual_size == entry.uncompressed_size && actual_crc == entry.crc32 {
                        Ok(Some((actual_sha, actual_size)))
                    } else {
                        Ok(None)
                    }
                })
                .await
                .map_err(|err| {
                    BackendError::Io(format!("Games.exe verification task failed: {err}"))
                })??;

            if let Some((sha, size)) = existing_match {
                (false, sha, size, 0)
            } else {
                match download_games_exe_via_range(
                    http,
                    runtime_dir,
                    &manifest,
                    entry,
                    &should_stop,
                    &mut on_progress,
                )
                .await?
                {
                    Some((sha, size, downloaded)) => (true, sha, size, downloaded),
                    None => return Ok(EndfieldRuntimeSyncOutcome::Interrupted),
                }
            }
        } else {
            // Fallback for servers that ignore Range headers and return HTTP 200.
            match download_games_exe_via_full_zip_fallback(
                http,
                runtime_dir,
                &manifest,
                &should_stop,
                &mut on_progress,
            )
            .await?
            {
                Some((sha, size, downloaded)) => (true, sha, size, downloaded),
                None => return Ok(EndfieldRuntimeSyncOutcome::Interrupted),
            }
        };

    let stamp = EndfieldRuntimeStamp {
        hgshim_version: manifest.version.clone(),
        games_exe_sha256,
        games_exe_size,
        bridge_exe_sha256: bridge_exe_sha256().to_string(),
        bridge_exe_size: bridge_exe_size(),
    };
    let dir_stamp = runtime_dir.to_path_buf();
    tokio::task::spawn_blocking(move || write_stamp_blocking(&dir_stamp, &stamp))
        .await
        .map_err(|err| BackendError::Io(format!("Stamp write task failed: {err}")))??;

    Ok(EndfieldRuntimeSyncOutcome::Completed(
        EndfieldRuntimeSyncReport {
            hgshim_version: manifest.version,
            games_exe_downloaded,
            bridge_exe_updated,
            bytes_downloaded,
        },
    ))
}
