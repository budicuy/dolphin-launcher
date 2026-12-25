//! Offline pure-Rust Arial-aliased Liberation Sans TTF installer for Unity games in Wine/Proton.
//!
//! Proton symlinks `drive_c/windows/Fonts/arial.ttf` to `LiberationSans-Regular.ttf`, whose
//! internal TrueType `name` table family is `"Liberation Sans"`. Unity on Windows reads TTF
//! files directly via FreeType and matches `family_name == "Arial"`, causing missing/invisible
//! UI text in games that rely on the built-in OS Arial font (e.g. Girls' Frontline 2: Exilium).
//!
//! This module copies the host's open-source Liberation Sans TTFs into the prefix's Fonts
//! directory with the `name` table family patched to `"Arial"`, and registers them in
//! `system.reg` without breaking overlay-to-shared `system.reg` symlinks.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use dolphin_domain::BackendError;

use crate::{atomic_write_bytes, upsert_wine_reg_string};

const LIBERATION_REGULAR_CANDIDATES: &[&str] = &[
    "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    "/usr/share/fonts/TTF/LiberationSans-Regular.ttf",
    "/usr/share/fonts/liberation-sans/LiberationSans-Regular.ttf",
];

fn find_host_liberation_sans() -> Option<(PathBuf, Option<PathBuf>)> {
    for candidate in LIBERATION_REGULAR_CANDIDATES {
        let regular = PathBuf::from(candidate);
        if regular.is_file() {
            let bold = regular
                .parent()
                .map(|dir| dir.join("LiberationSans-Bold.ttf"))
                .filter(|p| p.is_file());
            return Some((regular, bold));
        }
    }
    None
}

fn read_be_u16(data: &[u8], off: usize) -> Option<u16> {
    let bytes: [u8; 2] = data.get(off..off + 2)?.try_into().ok()?;
    Some(u16::from_be_bytes(bytes))
}

fn read_be_u32(data: &[u8], off: usize) -> Option<u32> {
    let bytes: [u8; 4] = data.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_be_bytes(bytes))
}

fn ttf_checksum(table: &[u8]) -> u32 {
    let mut sum: u32 = 0;
    let mut i = 0;
    while i < table.len() {
        let b0 = table[i] as u32;
        let b1 = *table.get(i + 1).unwrap_or(&0) as u32;
        let b2 = *table.get(i + 2).unwrap_or(&0) as u32;
        let b3 = *table.get(i + 3).unwrap_or(&0) as u32;
        let word = (b0 << 24) | (b1 << 16) | (b2 << 8) | b3;
        sum = sum.wrapping_add(word);
        i += 4;
    }
    sum
}

/// Checks whether a TTF buffer declares `expected_family` in any `name` table family record (ID 1).
pub(crate) fn ttf_has_family_name(data: &[u8], expected_family: &str) -> bool {
    let Some(num_tables) = read_be_u16(data, 4).map(usize::from) else {
        return false;
    };
    let mut name_table: Option<(usize, usize)> = None;
    for i in 0..num_tables {
        let off = 12 + i * 16;
        let Some(tag) = data.get(off..off + 4) else {
            return false;
        };
        if tag == b"name" {
            let Some(toff) = read_be_u32(data, off + 8).map(|v| v as usize) else {
                return false;
            };
            let Some(tlen) = read_be_u32(data, off + 12).map(|v| v as usize) else {
                return false;
            };
            name_table = Some((toff, tlen));
            break;
        }
    }
    let Some((name_off, name_len)) = name_table else {
        return false;
    };
    if name_off.saturating_add(name_len) > data.len() || name_len < 6 {
        return false;
    }
    let Some(count) = read_be_u16(data, name_off + 2).map(usize::from) else {
        return false;
    };
    let Some(str_off) = read_be_u16(data, name_off + 4).map(usize::from) else {
        return false;
    };
    for i in 0..count {
        let roff = name_off + 6 + i * 12;
        let (Some(pid), Some(nid), Some(len), Some(off)) = (
            read_be_u16(data, roff),
            read_be_u16(data, roff + 6),
            read_be_u16(data, roff + 8).map(usize::from),
            read_be_u16(data, roff + 10).map(usize::from),
        ) else {
            return false;
        };
        if nid != 1 {
            continue;
        }
        let start = name_off + str_off + off;
        let Some(raw) = data.get(start..start + len) else {
            continue;
        };
        let decoded = if pid == 0 || pid == 3 {
            let units: Vec<u16> = raw
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&c| u16::from_be_bytes(c))
                .collect();
            String::from_utf16_lossy(&units)
        } else {
            raw.iter().map(|&b| b as char).collect()
        };
        if decoded == expected_family {
            return true;
        }
    }
    false
}

/// Rewrites the TTF `name` table so family/full/postscript/typographic-family names (IDs 1, 4, 6,
/// 16) match `new_family`, recalculating all table checksums and `head.checkSumAdjustment`.
pub(crate) fn patch_ttf_family_name(data: &[u8], new_family: &str) -> Result<Vec<u8>, BackendError> {
    if data.len() < 12 {
        return Err(BackendError::Validation("TTF buffer too small".to_string()));
    }
    let num_tables = read_be_u16(data, 4)
        .ok_or_else(|| BackendError::Validation("Missing TTF table count".to_string()))?
        as usize;

    let mut tables: BTreeMap<[u8; 4], &[u8]> = BTreeMap::new();
    for i in 0..num_tables {
        let off = 12 + i * 16;
        let tag_slice = data
            .get(off..off + 4)
            .ok_or_else(|| BackendError::Validation("Truncated TTF directory".to_string()))?;
        let mut tag = [0u8; 4];
        tag.copy_from_slice(tag_slice);
        let toff = read_be_u32(data, off + 8)
            .ok_or_else(|| BackendError::Validation("Truncated TTF table offset".to_string()))?
            as usize;
        let tlen = read_be_u32(data, off + 12)
            .ok_or_else(|| BackendError::Validation("Truncated TTF table length".to_string()))?
            as usize;
        let slice = data.get(toff..toff + tlen).ok_or_else(|| {
            BackendError::Validation("TTF table extends past end of file".to_string())
        })?;
        tables.insert(tag, slice);
    }

    let name_bytes = *tables
        .get(b"name")
        .ok_or_else(|| BackendError::Validation("TTF missing name table".to_string()))?;
    if name_bytes.len() < 6 {
        return Err(BackendError::Validation("TTF name table truncated".to_string()));
    }
    let count = read_be_u16(name_bytes, 2).unwrap_or(0) as usize;
    let str_off = read_be_u16(name_bytes, 4).unwrap_or(0) as usize;

    let ps_name: String = new_family.chars().filter(|c| !c.is_whitespace()).collect();
    let utf16_family: Vec<u8> = new_family
        .encode_utf16()
        .flat_map(u16::to_be_bytes)
        .collect();
    let utf16_ps: Vec<u8> = ps_name
        .encode_utf16()
        .flat_map(u16::to_be_bytes)
        .collect();

    let mut recs: Vec<(u16, u16, u16, u16, u16, u16)> = Vec::with_capacity(count);
    let mut strings_blob: Vec<u8> = Vec::new();
    for i in 0..count {
        let roff = 6 + i * 12;
        let (Some(pid), Some(eid), Some(lid), Some(nid), Some(len), Some(off)) = (
            read_be_u16(name_bytes, roff),
            read_be_u16(name_bytes, roff + 2),
            read_be_u16(name_bytes, roff + 4),
            read_be_u16(name_bytes, roff + 6),
            read_be_u16(name_bytes, roff + 8),
            read_be_u16(name_bytes, roff + 10),
        ) else {
            return Err(BackendError::Validation("TTF name record truncated".to_string()));
        };
        let start = str_off + usize::from(off);
        let end = start + usize::from(len);
        let raw = name_bytes.get(start..end).ok_or_else(|| {
            BackendError::Validation("TTF name string out of bounds".to_string())
        })?;
        let replaced: Vec<u8> = match nid {
            1 | 4 | 16 => {
                if pid == 0 || pid == 3 {
                    utf16_family.clone()
                } else {
                    new_family.as_bytes().to_vec()
                }
            }
            6 => {
                if pid == 0 || pid == 3 {
                    utf16_ps.clone()
                } else {
                    ps_name.as_bytes().to_vec()
                }
            }
            _ => raw.to_vec(),
        };
        let new_off = u16::try_from(strings_blob.len()).map_err(|_| {
            BackendError::Validation("Patched TTF name table exceeded u16 offset".to_string())
        })?;
        let new_len = u16::try_from(replaced.len()).map_err(|_| {
            BackendError::Validation("Patched TTF name entry exceeded u16 length".to_string())
        })?;
        recs.push((pid, eid, lid, nid, new_len, new_off));
        strings_blob.extend_from_slice(&replaced);
    }

    let new_str_off = u16::try_from(6 + recs.len() * 12).map_err(|_| {
        BackendError::Validation("Patched TTF name header exceeded u16".to_string())
    })?;
    let mut new_name = Vec::with_capacity(usize::from(new_str_off) + strings_blob.len());
    new_name.extend_from_slice(&0u16.to_be_bytes());
    new_name.extend_from_slice(&(recs.len() as u16).to_be_bytes());
    new_name.extend_from_slice(&new_str_off.to_be_bytes());
    for (pid, eid, lid, nid, len, off) in recs {
        new_name.extend_from_slice(&pid.to_be_bytes());
        new_name.extend_from_slice(&eid.to_be_bytes());
        new_name.extend_from_slice(&lid.to_be_bytes());
        new_name.extend_from_slice(&nid.to_be_bytes());
        new_name.extend_from_slice(&len.to_be_bytes());
        new_name.extend_from_slice(&off.to_be_bytes());
    }
    new_name.extend_from_slice(&strings_blob);

    let table_count = tables.len();
    let mut search_range: u16 = 1;
    let mut entry_selector: u16 = 0;
    while usize::from(search_range) * 2 <= table_count {
        search_range *= 2;
        entry_selector += 1;
    }
    search_range *= 16;
    let range_shift = (table_count as u16).saturating_mul(16).saturating_sub(search_range);

    let body_offset = 12 + table_count * 16;
    let mut dir_entries = Vec::with_capacity(table_count * 16);
    let mut body = Vec::with_capacity(data.len() + 256);
    let mut head_body_pos: Option<usize> = None;

    for (tag, orig) in tables {
        let mut owned;
        let bytes: &[u8] = if &tag == b"name" {
            &new_name
        } else if &tag == b"head" {
            owned = orig.to_vec();
            if owned.len() >= 12 {
                owned[8..12].copy_from_slice(&0u32.to_be_bytes());
            }
            head_body_pos = Some(body.len());
            &owned
        } else {
            orig
        };

        let csum = ttf_checksum(bytes);
        let toff = (body_offset + body.len()) as u32;
        let tlen = bytes.len() as u32;
        dir_entries.extend_from_slice(&tag);
        dir_entries.extend_from_slice(&csum.to_be_bytes());
        dir_entries.extend_from_slice(&toff.to_be_bytes());
        dir_entries.extend_from_slice(&tlen.to_be_bytes());

        body.extend_from_slice(bytes);
        let pad = (4 - (bytes.len() % 4)) % 4;
        body.resize(body.len() + pad, 0);
    }

    let mut out = Vec::with_capacity(body_offset + body.len());
    out.extend_from_slice(&data[0..4]);
    out.extend_from_slice(&(table_count as u16).to_be_bytes());
    out.extend_from_slice(&search_range.to_be_bytes());
    out.extend_from_slice(&entry_selector.to_be_bytes());
    out.extend_from_slice(&range_shift.to_be_bytes());
    out.extend_from_slice(&dir_entries);
    out.extend_from_slice(&body);

    if let Some(hpos) = head_body_pos {
        let total = ttf_checksum(&out);
        let adj = 0xB1B0_AFBAu32.wrapping_sub(total);
        let adj_pos = body_offset + hpos + 8;
        if adj_pos + 4 <= out.len() {
            out[adj_pos..adj_pos + 4].copy_from_slice(&adj.to_be_bytes());
        }
    }

    Ok(out)
}

fn ensure_patched_font_file(src: &Path, dst: &Path) -> Result<bool, BackendError> {
    if let Ok(meta) = fs::symlink_metadata(dst)
        && meta.file_type().is_file()
        && let Ok(existing) = fs::read(dst)
        && ttf_has_family_name(&existing, "Arial")
    {
        return Ok(false);
    }

    let src_bytes = fs::read(src).map_err(|e| {
        BackendError::Io(format!("Failed to read host font {}: {e}", src.display()))
    })?;
    let patched = patch_ttf_family_name(&src_bytes, "Arial")?;

    if fs::symlink_metadata(dst).is_ok_and(|m| m.file_type().is_symlink()) {
        fs::remove_file(dst).map_err(|e| {
            BackendError::Io(format!(
                "Failed to remove font symlink {}: {e}",
                dst.display()
            ))
        })?;
    }
    atomic_write_bytes(dst, &patched).map_err(|e| {
        BackendError::Io(format!(
            "Failed to write Arial-aliased font {}: {e}",
            dst.display()
        ))
    })?;
    Ok(true)
}

fn ensure_unity_arial_font_with_sources(
    wineprefix: &Path,
    regular_src: &Path,
    bold_src: Option<&Path>,
) -> Result<bool, BackendError> {
    let fonts_dir = wineprefix.join("drive_c/windows/Fonts");
    if !fonts_dir.is_dir() {
        return Ok(false);
    }

    let mut changed = false;
    changed |= ensure_patched_font_file(regular_src, &fonts_dir.join("arial.ttf"))?;
    if let Some(bold) = bold_src {
        changed |= ensure_patched_font_file(bold, &fonts_dir.join("arialbd.ttf"))?;
    }

    let reg_path = wineprefix.join("system.reg");
    if reg_path.exists() {
        // Resolve symlink target so overlay -> shared system.reg symlinks are never severed.
        let target_reg = fs::canonicalize(&reg_path).unwrap_or(reg_path);
        if target_reg.is_file() {
            let original = fs::read_to_string(&target_reg).map_err(|e| {
                BackendError::Io(format!(
                    "Failed to read Wine system.reg at {}: {e}",
                    target_reg.display()
                ))
            })?;
            let section = r"Software\\Microsoft\\Windows NT\\CurrentVersion\\Fonts";
            let mut updated =
                upsert_wine_reg_string(&original, section, "Arial (TrueType)", "arial.ttf");
            if bold_src.is_some() {
                updated = upsert_wine_reg_string(
                    &updated,
                    section,
                    "Arial Bold (TrueType)",
                    "arialbd.ttf",
                );
            }
            if updated != original {
                atomic_write_bytes(&target_reg, updated.as_bytes()).map_err(|e| {
                    BackendError::Io(format!(
                        "Failed to write Wine system.reg at {}: {e}",
                        target_reg.display()
                    ))
                })?;
                changed = true;
            }
        }
    }

    Ok(changed)
}

/// Ensures `drive_c/windows/Fonts/arial.ttf` (and `arialbd.ttf`) in `wineprefix` are real
/// TrueType fonts declaring internal family `"Arial"` and registered in `system.reg`.
///
/// Safe, offline, and idempotent: returns `Ok(false)` when already configured, when the prefix
/// is not initialized yet, or when Liberation Sans is not installed on the host.
pub fn ensure_unity_arial_font(wineprefix: &Path) -> Result<bool, BackendError> {
    let Some((regular, bold)) = find_host_liberation_sans() else {
        return Ok(false);
    };
    ensure_unity_arial_font_with_sources(wineprefix, &regular, bold.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_minimal_ttf(family: &str) -> Vec<u8> {
        let mut name_table = Vec::new();
        let utf16: Vec<u8> = family.encode_utf16().flat_map(u16::to_be_bytes).collect();
        let ascii = family.as_bytes();
        // 2 records: platform 3 (Windows UTF-16BE) ID 1, platform 1 (Mac Roman) ID 1
        let str_off: u16 = 6 + 2 * 12;
        name_table.extend_from_slice(&0u16.to_be_bytes());
        name_table.extend_from_slice(&2u16.to_be_bytes());
        name_table.extend_from_slice(&str_off.to_be_bytes());
        // Rec 0: pid=3, eid=1, lid=0x0409, nid=1
        for v in [3u16, 1, 0x0409, 1, utf16.len() as u16, 0] {
            name_table.extend_from_slice(&v.to_be_bytes());
        }
        // Rec 1: pid=1, eid=0, lid=0, nid=1
        for v in [1u16, 0, 0, 1, ascii.len() as u16, utf16.len() as u16] {
            name_table.extend_from_slice(&v.to_be_bytes());
        }
        name_table.extend_from_slice(&utf16);
        name_table.extend_from_slice(ascii);

        let head_table = vec![0u8; 54];
        let body_off = 12 + 2 * 16;
        let head_len = head_table.len();
        let head_pad = (4 - (head_len % 4)) % 4;
        let name_off = body_off + head_len + head_pad;

        let mut out = Vec::new();
        out.extend_from_slice(&[0x00, 0x01, 0x00, 0x00]); // sfnt version
        out.extend_from_slice(&2u16.to_be_bytes());
        out.extend_from_slice(&32u16.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        // head entry
        out.extend_from_slice(b"head");
        out.extend_from_slice(&ttf_checksum(&head_table).to_be_bytes());
        out.extend_from_slice(&(body_off as u32).to_be_bytes());
        out.extend_from_slice(&(head_len as u32).to_be_bytes());
        // name entry
        out.extend_from_slice(b"name");
        out.extend_from_slice(&ttf_checksum(&name_table).to_be_bytes());
        out.extend_from_slice(&(name_off as u32).to_be_bytes());
        out.extend_from_slice(&(name_table.len() as u32).to_be_bytes());
        // bodies
        out.extend_from_slice(&head_table);
        out.resize(out.len() + head_pad, 0);
        out.extend_from_slice(&name_table);
        let name_pad = (4 - (name_table.len() % 4)) % 4;
        out.resize(out.len() + name_pad, 0);
        out
    }

    #[test]
    fn patch_ttf_family_name_rewrites_family_and_updates_checksum_adjustment() {
        let orig = build_minimal_ttf("Liberation Sans");
        assert!(ttf_has_family_name(&orig, "Liberation Sans"));
        assert!(!ttf_has_family_name(&orig, "Arial"));

        let patched = patch_ttf_family_name(&orig, "Arial").expect("patch");
        assert!(ttf_has_family_name(&patched, "Arial"));
        assert!(!ttf_has_family_name(&patched, "Liberation Sans"));
        assert_eq!(ttf_checksum(&patched), 0xB1B0_AFBA);
    }

    #[test]
    fn ensure_unity_arial_font_replaces_symlinks_preserves_overlay_reg_symlink_and_is_idempotent() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let host_dir = tmp.path().join("host_fonts");
        fs::create_dir_all(&host_dir).expect("host fonts dir");
        let reg_src = host_dir.join("LiberationSans-Regular.ttf");
        let bold_src = host_dir.join("LiberationSans-Bold.ttf");
        fs::write(&reg_src, build_minimal_ttf("Liberation Sans")).expect("write reg src");
        fs::write(&bold_src, build_minimal_ttf("Liberation Sans")).expect("write bold src");

        let shared_pfx = tmp.path().join("shared/pfx");
        let fonts_dir = shared_pfx.join("drive_c/windows/Fonts");
        fs::create_dir_all(&fonts_dir).expect("create fonts dir");
        std::os::unix::fs::symlink(&reg_src, fonts_dir.join("arial.ttf")).expect("symlink arial");
        std::os::unix::fs::symlink(&bold_src, fonts_dir.join("arialbd.ttf"))
            .expect("symlink arialbd");

        let shared_reg = shared_pfx.join("system.reg");
        fs::write(
            &shared_reg,
            "WINE REGISTRY Version 2\n\n[Software\\\\Microsoft\\\\Windows NT\\\\CurrentVersion\\\\Fonts] 1797450200\n\"Tahoma (TrueType)\"=\"tahoma.ttf\"\n",
        )
        .expect("write shared system.reg");

        let overlay_pfx = tmp.path().join("overlay/pfx");
        fs::create_dir_all(&overlay_pfx).expect("overlay pfx");
        std::os::unix::fs::symlink(shared_pfx.join("drive_c"), overlay_pfx.join("drive_c"))
            .expect("symlink drive_c");
        std::os::unix::fs::symlink(&shared_reg, overlay_pfx.join("system.reg"))
            .expect("symlink system.reg");

        assert!(
            ensure_unity_arial_font_with_sources(&overlay_pfx, &reg_src, Some(&bold_src))
                .expect("first apply")
        );

        // Symlinks in Fonts replaced with real Arial-named TTFs.
        assert!(
            fs::symlink_metadata(fonts_dir.join("arial.ttf"))
                .expect("arial meta")
                .file_type()
                .is_file()
        );
        assert!(ttf_has_family_name(
            &fs::read(fonts_dir.join("arial.ttf")).expect("read arial"),
            "Arial"
        ));
        assert!(ttf_has_family_name(
            &fs::read(fonts_dir.join("arialbd.ttf")).expect("read arialbd"),
            "Arial"
        ));

        // Overlay system.reg symlink MUST remain intact, with shared system.reg updated.
        assert!(
            fs::symlink_metadata(overlay_pfx.join("system.reg"))
                .expect("overlay reg meta")
                .file_type()
                .is_symlink()
        );
        let reg_text = fs::read_to_string(&shared_reg).expect("read shared system.reg");
        assert!(reg_text.contains("\"Arial (TrueType)\"=\"arial.ttf\""));
        assert!(reg_text.contains("\"Arial Bold (TrueType)\"=\"arialbd.ttf\""));
        assert!(reg_text.contains("\"Tahoma (TrueType)\"=\"tahoma.ttf\""));

        // Second call is idempotent.
        assert!(
            !ensure_unity_arial_font_with_sources(&overlay_pfx, &reg_src, Some(&bold_src))
                .expect("second apply")
        );
    }

    #[test]
    fn ensure_unity_arial_font_noops_safely_when_fonts_dir_missing() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let missing_src = tmp.path().join("nonexistent.ttf");
        assert!(
            !ensure_unity_arial_font_with_sources(tmp.path(), &missing_src, None)
                .expect("missing fonts dir")
        );
    }
}
