//! Embedding a Windows `.ico` file into a PE executable's resource section.
//!
//! Copying `app.ico` beside the `.exe` lets the runtime set the open window's
//! icon, but File Explorer, Start menu shortcuts, Task Manager and pinned
//! taskbar icons read the `RT_GROUP_ICON` / `RT_ICON` resources embedded in
//! the executable itself. On Windows hosts this module parses the `.ico` and
//! writes those resources into the bundled `.exe` using `BeginUpdateResourceW`
//! / `UpdateResourceW` / `EndUpdateResourceW`, requiring no external `rc.exe`.

use std::path::Path;

use anyhow::{Context, bail};

use super::Reporter;

/// Embed `bundle_dir/app.ico` into `exe_path` when present, reporting success
/// or warning without aborting if the file is absent or not a PE/ICO pair.
pub(super) fn embed_bundled_icon(exe_path: &Path, bundle_dir: &Path, reporter: &dyn Reporter) {
    let ico = bundle_dir.join("app.ico");
    if !ico.is_file() {
        return;
    }
    match embed_icon_into_exe(exe_path, &ico) {
        Ok(()) => reporter.note(format!("Embedded icon into {}", exe_path.display())),
        Err(err) => reporter.note(format!(
            "warning: could not embed icon into {}: {err}",
            exe_path.display()
        )),
    }
}

/// Parsed `.ico` image slices plus the packed `RT_GROUP_ICON` directory payload.
pub(super) struct ParsedIco<'a> {
    pub(super) images: Vec<&'a [u8]>,
    pub(super) group_icon: Vec<u8>,
}

/// Parse an `.ico` byte slice into individual `RT_ICON` payloads and a packed
/// `RT_GROUP_ICON` (`GRPICONDIR` + `GRPICONDIRENTRY[]`) directory.
///
/// Entries receive 1-based resource IDs (`1..=count`) matching their index in
/// `images`.
pub(super) fn parse_ico(bytes: &[u8]) -> anyhow::Result<ParsedIco<'_>> {
    const HEADER_LEN: usize = 6;
    const DIR_ENTRY_LEN: usize = 16;
    const GROUP_ENTRY_LEN: usize = 14;

    if bytes.len() < HEADER_LEN {
        bail!("ICO file is too short ({} bytes)", bytes.len());
    }
    let reserved = u16::from_le_bytes([bytes[0], bytes[1]]);
    let icon_type = u16::from_le_bytes([bytes[2], bytes[3]]);
    let count = usize::from(u16::from_le_bytes([bytes[4], bytes[5]]));
    if reserved != 0 || icon_type != 1 {
        bail!("not a valid ICO file (reserved={reserved}, type={icon_type})");
    }
    if count == 0 {
        bail!("ICO file contains no icon images");
    }

    let table_end = HEADER_LEN
        .checked_add(count.saturating_mul(DIR_ENTRY_LEN))
        .context("ICO directory table size overflow")?;
    if bytes.len() < table_end {
        bail!(
            "ICO file truncated: expected at least {table_end} bytes for {count} entries, got {}",
            bytes.len()
        );
    }

    let mut images = Vec::with_capacity(count);
    let mut group_icon = Vec::with_capacity(HEADER_LEN + count * GROUP_ENTRY_LEN);
    group_icon.extend_from_slice(&0u16.to_le_bytes());
    group_icon.extend_from_slice(&1u16.to_le_bytes());
    group_icon.extend_from_slice(&(count as u16).to_le_bytes());

    for index in 0..count {
        let off = HEADER_LEN + index * DIR_ENTRY_LEN;
        let width = bytes[off];
        let height = bytes[off + 1];
        let color_count = bytes[off + 2];
        let entry_reserved = bytes[off + 3];
        let raw_planes = u16::from_le_bytes([bytes[off + 4], bytes[off + 5]]);
        let raw_bit_count = u16::from_le_bytes([bytes[off + 6], bytes[off + 7]]);
        let bytes_in_res = u32::from_le_bytes([
            bytes[off + 8],
            bytes[off + 9],
            bytes[off + 10],
            bytes[off + 11],
        ]);
        let image_offset = u32::from_le_bytes([
            bytes[off + 12],
            bytes[off + 13],
            bytes[off + 14],
            bytes[off + 15],
        ]);

        let res_len = usize::try_from(bytes_in_res).context("ICO entry length overflow")?;
        let img_start = usize::try_from(image_offset).context("ICO entry offset overflow")?;
        let img_end = img_start
            .checked_add(res_len)
            .context("ICO entry range overflow")?;
        if res_len == 0 || img_end > bytes.len() {
            bail!(
                "ICO entry {index} range {img_start}..{img_end} is invalid for {} byte file",
                bytes.len()
            );
        }

        // Normalize 0 planes/bit-count fields that PNG-in-ICO encoders emit so
        // every Windows Shell icon loader accepts the group directory entry.
        let planes = if raw_planes == 0 { 1 } else { raw_planes };
        let bit_count = if raw_bit_count == 0 {
            32
        } else {
            raw_bit_count
        };
        let resource_id = u16::try_from(index + 1).context("too many icon entries for RT_ICON")?;

        images.push(&bytes[img_start..img_end]);
        group_icon.push(width);
        group_icon.push(height);
        group_icon.push(color_count);
        group_icon.push(entry_reserved);
        group_icon.extend_from_slice(&planes.to_le_bytes());
        group_icon.extend_from_slice(&bit_count.to_le_bytes());
        group_icon.extend_from_slice(&bytes_in_res.to_le_bytes());
        group_icon.extend_from_slice(&resource_id.to_le_bytes());
    }

    Ok(ParsedIco { images, group_icon })
}

/// Embed `ico_path` as the primary icon (`RT_GROUP_ICON` id 1) of the Windows
/// executable at `exe_path`.
///
/// On non-Windows hosts this is a no-op returning `Ok(())`.
#[cfg(windows)]
pub(super) fn embed_icon_into_exe(exe_path: &Path, ico_path: &Path) -> anyhow::Result<()> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    const RT_ICON: usize = 3;
    const RT_GROUP_ICON: usize = 14;
    const GROUP_ICON_ID: usize = 1;
    const LANG_NEUTRAL: u16 = 0;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn BeginUpdateResourceW(p_file_name: *const u16, b_delete_existing_resources: i32)
        -> *mut c_void;
        fn UpdateResourceW(
            h_update: *mut c_void,
            lp_type: *const u16,
            lp_name: *const u16,
            w_language: u16,
            lp_data: *const c_void,
            cb: u32,
        ) -> i32;
        fn EndUpdateResourceW(h_update: *mut c_void, f_discard: i32) -> i32;
    }

    let ico_bytes =
        std::fs::read(ico_path).with_context(|| format!("reading {}", ico_path.display()))?;
    let parsed = parse_ico(&ico_bytes)
        .with_context(|| format!("parsing Windows icon {}", ico_path.display()))?;

    let exe_wide: Vec<u16> = exe_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    // SAFETY: `exe_wide` is a valid NUL-terminated UTF-16 path string.
    let handle = unsafe { BeginUpdateResourceW(exe_wide.as_ptr(), 0) };
    if handle.is_null() {
        let err = std::io::Error::last_os_error();
        bail!("BeginUpdateResourceW failed for {}: {err}", exe_path.display());
    }

    let mut update_err: Option<anyhow::Error> = None;
    for (idx, image) in parsed.images.iter().enumerate() {
        let res_id = idx + 1;
        let Ok(len) = u32::try_from(image.len()) else {
            update_err = Some(anyhow::anyhow!("icon image {res_id} exceeds 4 GiB"));
            break;
        };
        // SAFETY: `handle` is a valid update handle from `BeginUpdateResourceW`,
        // `RT_ICON` / `res_id` are Win32 integer resource IDs (`MAKEINTRESOURCEW`),
        // and `image` is a valid readable slice of `len` bytes.
        let ok = unsafe {
            UpdateResourceW(
                handle,
                RT_ICON as *const u16,
                res_id as *const u16,
                LANG_NEUTRAL,
                image.as_ptr().cast(),
                len,
            )
        };
        if ok == 0 {
            let err = std::io::Error::last_os_error();
            update_err = Some(anyhow::anyhow!(
                "UpdateResourceW(RT_ICON, {res_id}) failed: {err}"
            ));
            break;
        }
    }

    if update_err.is_none() {
        let group_len = u32::try_from(parsed.group_icon.len())
            .context("RT_GROUP_ICON payload exceeds 4 GiB")?;
        // SAFETY: `handle` is valid, `RT_GROUP_ICON` / `GROUP_ICON_ID` are Win32
        // integer resource IDs, and `parsed.group_icon` is a valid readable slice.
        let ok = unsafe {
            UpdateResourceW(
                handle,
                RT_GROUP_ICON as *const u16,
                GROUP_ICON_ID as *const u16,
                LANG_NEUTRAL,
                parsed.group_icon.as_ptr().cast(),
                group_len,
            )
        };
        if ok == 0 {
            let err = std::io::Error::last_os_error();
            update_err = Some(anyhow::anyhow!(
                "UpdateResourceW(RT_GROUP_ICON, 1) failed: {err}"
            ));
        }
    }

    if let Some(err) = update_err {
        // SAFETY: Discard pending updates and release the handle.
        unsafe {
            EndUpdateResourceW(handle, 1);
        }
        return Err(err);
    }

    // SAFETY: Commit all staged resource updates and release the handle.
    let committed = unsafe { EndUpdateResourceW(handle, 0) };
    if committed == 0 {
        let err = std::io::Error::last_os_error();
        bail!(
            "EndUpdateResourceW failed for {}: {err}",
            exe_path.display()
        );
    }
    Ok(())
}

#[cfg(not(windows))]
pub(super) fn embed_icon_into_exe(_exe_path: &Path, _ico_path: &Path) -> anyhow::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_ico() -> Vec<u8> {
        let img1 = b"\x89PNG\r\n\x1a\nONE";
        let img2 = b"\x89PNG\r\n\x1a\nSECOND";
        let header_and_dir = 6 + 2 * 16;
        let off1 = header_and_dir as u32;
        let off2 = off1 + img1.len() as u32;

        let mut ico = Vec::new();
        // ICONDIR: reserved=0, type=1, count=2
        ico.extend_from_slice(&0u16.to_le_bytes());
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&2u16.to_le_bytes());
        // Entry 1: 16x16, planes=0 (normalized to 1), bpp=32
        ico.extend_from_slice(&[16, 16, 0, 0]);
        ico.extend_from_slice(&0u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(img1.len() as u32).to_le_bytes());
        ico.extend_from_slice(&off1.to_le_bytes());
        // Entry 2: 256x256 (0,0), planes=1, bpp=0 (normalized to 32)
        ico.extend_from_slice(&[0, 0, 0, 0]);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&0u16.to_le_bytes());
        ico.extend_from_slice(&(img2.len() as u32).to_le_bytes());
        ico.extend_from_slice(&off2.to_le_bytes());
        ico.extend_from_slice(img1);
        ico.extend_from_slice(img2);
        ico
    }

    #[test]
    fn parses_ico_into_rt_icon_images_and_packed_group_icon() {
        let ico = sample_ico();
        let parsed = parse_ico(&ico).expect("valid ICO should parse");

        assert_eq!(parsed.images.len(), 2);
        assert_eq!(parsed.images[0], b"\x89PNG\r\n\x1a\nONE");
        assert_eq!(parsed.images[1], b"\x89PNG\r\n\x1a\nSECOND");
        // 6-byte GRPICONDIR + 2 * 14-byte GRPICONDIRENTRY
        assert_eq!(parsed.group_icon.len(), 6 + 2 * 14);
        assert_eq!(&parsed.group_icon[0..6], &[0, 0, 1, 0, 2, 0]);
        // Entry 1 normalized planes=1, bpp=32, resource id=1
        assert_eq!(&parsed.group_icon[6..10], &[16, 16, 0, 0]);
        assert_eq!(&parsed.group_icon[10..14], &[1, 0, 32, 0]);
        assert_eq!(&parsed.group_icon[18..20], &[1, 0]);
        // Entry 2 normalized planes=1, bpp=32, resource id=2
        assert_eq!(&parsed.group_icon[20..24], &[0, 0, 0, 0]);
        assert_eq!(&parsed.group_icon[24..28], &[1, 0, 32, 0]);
        assert_eq!(&parsed.group_icon[32..34], &[2, 0]);
    }

    #[test]
    fn rejects_invalid_or_truncated_ico_files() {
        assert!(parse_ico(b"").is_err());
        assert!(parse_ico(b"ico").is_err());
        // Cursor type (2) instead of icon (1)
        assert!(parse_ico(&[0, 0, 2, 0, 1, 0]).is_err());
        // Zero entries
        assert!(parse_ico(&[0, 0, 1, 0, 0, 0]).is_err());
        // Truncated payload
        let mut truncated = sample_ico();
        truncated.pop();
        assert!(parse_ico(&truncated).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn embeds_icon_resource_extractable_by_windows_shell() {
        use std::ffi::c_void;
        use std::os::windows::ffi::OsStrExt;

        #[link(name = "shell32")]
        unsafe extern "system" {
            fn ExtractIconExW(
                lpsz_file: *const u16,
                n_icon_index: i32,
                phicon_large: *mut *mut c_void,
                phicon_small: *mut *mut c_void,
                n_icons: u32,
            ) -> u32;
        }

        let dir = tempfile::tempdir().expect("tempdir");
        let exe_copy = dir.path().join("probe.exe");
        let ico_path = dir.path().join("app.ico");
        std::fs::copy(std::env::current_exe().expect("current_exe"), &exe_copy)
            .expect("copy test exe");
        std::fs::write(&ico_path, sample_ico()).expect("write sample ico");

        embed_icon_into_exe(&exe_copy, &ico_path).expect("embed icon into PE copy");

        let wide: Vec<u16> = exe_copy
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // Passing `n_icon_index = -1` asks Windows Shell how many icon groups the PE holds.
        // SAFETY: `wide` is NUL-terminated UTF-16 and null output pointers query the count.
        let icon_groups = unsafe {
            ExtractIconExW(
                wide.as_ptr(),
                -1,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            )
        };
        assert!(
            icon_groups >= 1,
            "expected Windows Shell to find at least 1 embedded icon group, got {icon_groups}"
        );
    }
}
