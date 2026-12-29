//! Windows filesystem operations for Smooth's native File Explorer.
//! All slow or blocking operations run on worker threads and report back via `Post`.
use crate::image::Pixels;
use crate::util::{data_dir, now, thread, to_local};
use crate::Post;
use smooth_core::explorer::{
    display_path, file_ext, file_name, join_path, unique_dest_name, validate_name, DriveInfo, DriveKind, EntryKind, FsEntry, OpProgress, Shortcut, ShortcutKind,
};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Instant, UNIX_EPOCH};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Diagnostics::Debug::{SetThreadErrorMode, SEM_FAILCRITICALERRORS};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Extended-length path (`\\?\`) so Windows handles paths longer than MAX_PATH (260 chars).
pub fn long_path(path: &str) -> PathBuf {
    let clean = path.replace('/', r"\");
    if clean.starts_with(r"\\?\") {
        return PathBuf::from(clean);
    }
    if clean.len() < 240 {
        return PathBuf::from(clean);
    }
    if let Some(rest) = clean.strip_prefix(r"\\") {
        PathBuf::from(format!(r"\\?\UNC\{rest}"))
    } else if clean.as_bytes().get(1) == Some(&b':') {
        PathBuf::from(format!(r"\\?\{clean}"))
    } else {
        PathBuf::from(clean)
    }
}

/// Enumerate Windows drive letters and metadata safely without blocking on unready drives.
pub fn list_drives() -> Vec<DriveInfo> {
    let mut prev_mode = Default::default();
    unsafe {
        let _ = SetThreadErrorMode(SEM_FAILCRITICALERRORS, Some(&mut prev_mode));
    }
    let mask = unsafe { GetLogicalDrives() };
    let mut drives = Vec::new();
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root = format!("{letter}:\\");
        let wroot = HSTRING::from(&root);
        let kind = match unsafe { GetDriveTypeW(&wroot) } {
            2 => DriveKind::Removable,
            3 => DriveKind::Fixed,
            4 => DriveKind::Network,
            5 => DriveKind::Optical,
            6 => DriveKind::Ram,
            _ => DriveKind::Unknown,
        };
        let mut vol_name = [0u16; 260];
        let mut fs_name = [0u16; 64];
        let info_ok = unsafe { GetVolumeInformationW(&wroot, Some(&mut vol_name), None, None, None, Some(&mut fs_name)) }.is_ok();
        let mut free_avail = 0u64;
        let mut total = 0u64;
        let mut total_free = 0u64;
        let space_ok = if info_ok {
            unsafe { GetDiskFreeSpaceExW(&wroot, Some(&mut free_avail), Some(&mut total), Some(&mut total_free)) }.is_ok()
        } else {
            false
        };
        let label = if info_ok { crate::util::text(&vol_name) } else { String::new() };
        let fs = if info_ok { crate::util::text(&fs_name) } else { String::new() };
        drives.push(DriveInfo {
            letter,
            root,
            label,
            fs,
            kind,
            total_bytes: if space_ok { total } else { 0 },
            free_bytes: if space_ok { total_free } else { 0 },
            ready: info_ok,
        });
    }
    unsafe {
        let _ = SetThreadErrorMode(prev_mode, None);
    }
    drives
}

/// Standard user folder shortcuts.
pub fn shortcuts() -> Vec<Shortcut> {
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    if home.is_empty() {
        return Vec::new();
    }
    let candidates = [
        ("Home", ShortcutKind::Home, home.clone()),
        ("Desktop", ShortcutKind::Desktop, join_path(&home, "Desktop")),
        ("Documents", ShortcutKind::Documents, join_path(&home, "Documents")),
        ("Downloads", ShortcutKind::Downloads, join_path(&home, "Downloads")),
        ("Pictures", ShortcutKind::Pictures, join_path(&home, "Pictures")),
        ("Music", ShortcutKind::Music, join_path(&home, "Music")),
        ("Videos", ShortcutKind::Videos, join_path(&home, "Videos")),
    ];
    candidates.into_iter().filter(|(_, _, p)| Path::new(p).exists()).map(|(name, kind, path)| Shortcut { name: name.into(), path, kind }).collect()
}

pub fn default_dir() -> String {
    std::env::var("USERPROFILE").ok().filter(|s| !s.is_empty() && Path::new(s).exists()).unwrap_or_else(|| r"C:\".into())
}

fn entry_from_dir_entry(de: fs::DirEntry) -> Option<FsEntry> {
    let name = de.file_name().to_string_lossy().into_owned();
    let raw_path = display_path(&de.path().to_string_lossy());
    let meta = fs::symlink_metadata(de.path()).or_else(|_| de.metadata()).ok();
    let (kind, size, modified, readonly, hidden) = match meta {
        Some(m) => {
            let ft = m.file_type();
            let k = if ft.is_dir() {
                EntryKind::Folder
            } else if ft.is_symlink() {
                EntryKind::Link
            } else {
                EntryKind::File
            };
            let s = if k == EntryKind::Folder { 0 } else { m.len() };
            let mod_ts = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| to_local(d.as_secs() as i64))
                .unwrap_or(0);
            use std::os::windows::fs::MetadataExt;
            let attrs = m.file_attributes();
            let ro = attrs & FILE_ATTRIBUTE_READONLY.0 != 0;
            let hid = attrs & FILE_ATTRIBUTE_HIDDEN.0 != 0 || attrs & FILE_ATTRIBUTE_SYSTEM.0 != 0;
            (k, s, mod_ts, ro, hid)
        }
        None => (EntryKind::File, 0, 0, false, false),
    };
    let ext = if kind == EntryKind::Folder { String::new() } else { file_ext(&name) };
    Some(FsEntry { name, path: raw_path, ext, kind, size, modified, readonly, hidden })
}

/// Synchronously list a directory, returning a friendly error string on access denied / missing / unready drive.
pub fn read_directory(path: &str) -> std::result::Result<Vec<FsEntry>, String> {
    let lp = long_path(path);
    let rd = fs::read_dir(&lp).map_err(|e| friendly_io_err(&e))?;
    let mut entries = Vec::new();
    for item in rd.flatten() {
        if let Some(entry) = entry_from_dir_entry(item) {
            entries.push(entry);
        }
    }
    Ok(entries)
}

/// Asynchronous directory listing on a worker thread.
pub fn list_dir_async(req_id: u64, path: String, post: Post<(u64, String, std::result::Result<Vec<FsEntry>, String>)>) {
    thread("explorer-list", move || {
        let res = read_directory(&path);
        post((req_id, path, res));
    });
}

/// Recursive cancellable search under `root`.
pub fn search_async(req_id: u64, root: String, query: String, cancel: Arc<AtomicBool>, post: Post<(u64, String, Vec<FsEntry>)>) {
    thread("explorer-search", move || {
        let q = query.trim().to_lowercase();
        let mut results = Vec::new();
        let mut stack = vec![long_path(&root)];
        let limit = 400usize;
        let max_dirs = 4_000usize;
        let mut visited = 0usize;
        while let Some(dir) = stack.pop() {
            if cancel.load(Relaxed) || results.len() >= limit || visited >= max_dirs {
                break;
            }
            visited += 1;
            let Ok(rd) = fs::read_dir(&dir) else { continue };
            for item in rd.flatten() {
                if cancel.load(Relaxed) {
                    break;
                }
                let name = item.file_name().to_string_lossy().into_owned();
                let is_dir = item.file_type().is_ok_and(|t| t.is_dir());
                if name.to_lowercase().contains(&q) {
                    if let Some(entry) = entry_from_dir_entry(item) {
                        results.push(entry);
                        if results.len() >= limit {
                            break;
                        }
                    }
                } else if is_dir && !matches!(name.as_str(), "$Recycle.Bin" | "System Volume Information" | "node_modules" | ".git") {
                    stack.push(item.path());
                }
            }
        }
        if !cancel.load(Relaxed) {
            post((req_id, query, results));
        }
    });
}

fn friendly_io_err(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::PermissionDenied => "Access denied by Windows".into(),
        std::io::ErrorKind::NotFound => "Path not found or drive unavailable".into(),
        std::io::ErrorKind::AlreadyExists => "An item with that name already exists".into(),
        _ => {
            if let Some(code) = e.raw_os_error() {
                match code {
                    5 => "Access denied by Windows".into(),
                    21 => "Drive is not ready".into(),
                    3 => "Folder does not exist".into(),
                    _ => format!("{e}"),
                }
            } else {
                format!("{e}")
            }
        }
    }
}

fn dir_entry_names(dir: &Path) -> Vec<String> {
    fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default()
}

/// Create a new folder without overwriting an existing one.
pub fn create_folder(dir: &str, name: &str) -> std::result::Result<String, String> {
    validate_name(name).map_err(|e| e.to_string())?;
    let parent = long_path(dir);
    let existing = dir_entry_names(&parent);
    let final_name = unique_dest_name(&existing, name, true);
    let target = parent.join(&final_name);
    fs::create_dir(&target).map_err(|e| friendly_io_err(&e))?;
    Ok(display_path(&target.to_string_lossy()))
}

/// Rename a file or folder without silently overwriting an existing item.
pub fn rename_entry(path: &str, new_name: &str) -> std::result::Result<String, String> {
    validate_name(new_name).map_err(|e| e.to_string())?;
    let src = long_path(path);
    let Some(parent) = src.parent() else { return Err("Cannot rename a drive root".into()) };
    let old_name = file_name(path);
    if old_name == new_name {
        return Ok(display_path(path));
    }
    let dst = parent.join(new_name);
    // Allow case-only rename on Windows; block colliding with a different existing item.
    if dst.exists() && !old_name.eq_ignore_ascii_case(new_name) {
        return Err("An item with that name already exists".into());
    }
    fs::rename(&src, &dst).map_err(|e| friendly_io_err(&e))?;
    Ok(display_path(&dst.to_string_lossy()))
}

fn measure_tree(path: &Path) -> (u64, usize) {
    let mut bytes = 0u64;
    let mut items = 0usize;
    let mut stack = vec![path.to_path_buf()];
    while let Some(p) = stack.pop() {
        items += 1;
        let Ok(meta) = fs::symlink_metadata(&p) else { continue };
        if meta.is_dir() {
            if let Ok(rd) = fs::read_dir(&p) {
                for de in rd.flatten() {
                    stack.push(de.path());
                }
            }
        } else {
            bytes += meta.len();
        }
    }
    (bytes, items)
}

fn copy_file_chunked(src: &Path, dst: &Path, cancel: &AtomicBool, prog: &mut OpProgress, on_prog: &mut impl FnMut(&OpProgress)) -> std::result::Result<(), String> {
    let mut in_f = fs::File::open(src).map_err(|e| friendly_io_err(&e))?;
    let mut out_f = fs::File::create(dst).map_err(|e| friendly_io_err(&e))?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut last_tick = Instant::now();
    loop {
        if cancel.load(Relaxed) {
            let _ = fs::remove_file(dst);
            return Err("Cancelled".into());
        }
        let n = in_f.read(&mut buf).map_err(|e| friendly_io_err(&e))?;
        if n == 0 {
            break;
        }
        out_f.write_all(&buf[..n]).map_err(|e| friendly_io_err(&e))?;
        prog.done_bytes += n as u64;
        if last_tick.elapsed().as_millis() >= 60 {
            on_prog(prog);
            last_tick = Instant::now();
        }
    }
    prog.done_items += 1;
    on_prog(prog);
    Ok(())
}

fn copy_entry_recursive(src: &Path, dst: &Path, cancel: &AtomicBool, prog: &mut OpProgress, on_prog: &mut impl FnMut(&OpProgress)) -> std::result::Result<(), String> {
    if cancel.load(Relaxed) {
        return Err("Cancelled".into());
    }
    prog.current = file_name(&src.to_string_lossy());
    if src.is_dir() {
        fs::create_dir_all(dst).map_err(|e| friendly_io_err(&e))?;
        prog.done_items += 1;
        let rd = fs::read_dir(src).map_err(|e| friendly_io_err(&e))?;
        for de in rd.flatten() {
            let child_src = de.path();
            let child_dst = dst.join(de.file_name());
            copy_entry_recursive(&child_src, &child_dst, cancel, prog, on_prog)?;
        }
        Ok(())
    } else {
        copy_file_chunked(src, dst, cancel, prog, on_prog)
    }
}

/// Copy or move files/folders into `dest_dir` safely (never silently overwriting).
pub fn transfer_items(
    sources: Vec<String>,
    dest_dir: String,
    is_move: bool,
    cancel: Arc<AtomicBool>,
    on_progress: Post<OpProgress>,
) -> std::result::Result<usize, String> {
    let dest_root = long_path(&dest_dir);
    let mut existing = dir_entry_names(&dest_root);
    let (mut total_bytes, mut total_items) = (0u64, 0usize);
    for s in &sources {
        let (b, i) = measure_tree(&long_path(s));
        total_bytes += b;
        total_items += i;
    }
    let mut prog = OpProgress {
        label: if is_move { "Moving…".into() } else { "Copying…".into() },
        current: String::new(),
        done_bytes: 0,
        total_bytes,
        done_items: 0,
        total_items,
    };
    let mut cb = |p: &OpProgress| on_progress(p.clone());
    cb(&prog);

    let mut done_top = 0usize;
    for s in &sources {
        if cancel.load(Relaxed) {
            return Err("Cancelled".into());
        }
        let src = long_path(s);
        let desired = file_name(s);
        let is_dir = src.is_dir();
        // Prevent moving/copying a folder into itself.
        if is_dir && display_path(&dest_dir).to_lowercase().starts_with(&display_path(s).to_lowercase()) {
            return Err(format!("Cannot place '{desired}' inside itself"));
        }
        let final_name = unique_dest_name(&existing, &desired, is_dir);
        let dst = dest_root.join(&final_name);
        existing.push(final_name);

        if is_move && fs::rename(&src, &dst).is_ok() {
            prog.done_items += 1;
            cb(&prog);
            done_top += 1;
            continue;
        }
        copy_entry_recursive(&src, &dst, &cancel, &mut prog, &mut cb)?;
        if is_move {
            if is_dir {
                fs::remove_dir_all(&src).map_err(|e| friendly_io_err(&e))?;
            } else {
                fs::remove_file(&src).map_err(|e| friendly_io_err(&e))?;
            }
        }
        done_top += 1;
    }
    Ok(done_top)
}

/// Move items to the Windows Recycle Bin (safe default).
pub fn delete_to_recycle_bin(paths: &[String]) -> std::result::Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    let mut from_utf16: Vec<u16> = Vec::new();
    for p in paths {
        from_utf16.extend(display_path(p).encode_utf16());
        from_utf16.push(0);
    }
    from_utf16.push(0);
    let mut op = SHFILEOPSTRUCTW {
        hwnd: HWND::default(),
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from_utf16.as_ptr()),
        pTo: PCWSTR::null(),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT).0 as u16,
        fAnyOperationsAborted: BOOL(0),
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: PCWSTR::null(),
    };
    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc != 0 {
        return Err(format!("Could not delete item (Windows error {rc})"));
    }
    if op.fAnyOperationsAborted.as_bool() {
        return Err("Delete operation was cancelled".into());
    }
    Ok(())
}

/// Open the native Windows Properties dialog for a path.
pub fn show_properties(path: &str) {
    let verb = HSTRING::from("properties");
    let file = HSTRING::from(display_path(path));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_INVOKEIDLIST,
        hwnd: HWND::default(),
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOW.0,
        ..Default::default()
    };
    unsafe {
        let _ = ShellExecuteExW(&mut info);
    }
}

/// Pick a single folder via the native Windows dialog.
pub fn pick_folder(title: &str) -> Option<String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        dlg.SetTitle(&HSTRING::from(title)).ok()?;
        let opts = dlg.GetOptions().ok()?;
        dlg.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        dlg.Show(None).ok()?;
        let item = dlg.GetResult().ok()?;
        let path = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        Some(crate::util::take(path))
    }
}

/// Pick one or more files with an optional filter label and pattern (e.g. `("Cursor files", "*.cur;*.ani")`).
pub fn pick_files(title: &str, filter: Option<(&str, &str)>, multi: bool) -> Vec<String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let Ok(dlg) = CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) else {
            return Vec::new();
        };
        let _ = dlg.SetTitle(&HSTRING::from(title));
        let mut opts = dlg.GetOptions().unwrap_or_default() | FOS_FORCEFILESYSTEM;
        if multi {
            opts |= FOS_ALLOWMULTISELECT;
        }
        let _ = dlg.SetOptions(opts);
        if let Some((name, pat)) = filter {
            let n = HSTRING::from(name);
            let p = HSTRING::from(pat);
            let spec = [windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC { pszName: PCWSTR(n.as_ptr()), pszSpec: PCWSTR(p.as_ptr()) }];
            let _ = dlg.SetFileTypes(&spec);
        }
        if dlg.Show(None).is_err() {
            return Vec::new();
        }
        let Ok(items) = dlg.GetResults() else { return Vec::new() };
        let count = items.GetCount().unwrap_or(0);
        let mut out = Vec::new();
        for i in 0..count {
            if let Ok(it) = items.GetItemAt(i) {
                if let Ok(p) = it.GetDisplayName(SIGDN_FILESYSPATH) {
                    out.push(crate::util::take(p));
                }
            }
        }
        out
    }
}

/// Utility: ensure a directory exists under Smooth's data dir.
pub fn ensure_subdir(name: &str) -> std::result::Result<PathBuf, String> {
    let dir = data_dir().join(name);
    fs::create_dir_all(&dir).map_err(|e| friendly_io_err(&e))?;
    Ok(dir)
}

/// Unused helper guard so `now` / `Pixels` stay ready if thumbnails are added later.
#[allow(dead_code)]
fn _keep_imports(_: Pixels) -> i64 {
    now()
}
