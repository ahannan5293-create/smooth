//! Native Rust File Explorer view, styled with Smooth's glass design system.
use crate::state::*;
use crate::ui::*;
use smooth_compose::Align;
use smooth_core::color::Color;
use smooth_core::explorer::{
    breadcrumbs, file_category, format_bytes, format_modified, ClipboardOp, EntryKind, FsEntry, ShortcutKind, SortKey, SortOrder, ViewMode,
};
use smooth_core::i18n::tr;
use smooth_core::{rect, Rect};

pub const W: f32 = 960.0;
pub const H: f32 = 640.0;
const NAV: f32 = 216.0;
const ROW_H: f32 = 38.0;
const GRID_COLS: usize = 5;
const GRID_H: f32 = 96.0;
const PROPS_W: f32 = 236.0;

pub fn size(_st: &State, ctx: Ctx) -> (f32, f32) {
    (W.min((ctx.w - 28.0).max(480.0)), H.min((ctx.h - 86.0).max(360.0)))
}

fn shortcut_glyph(k: ShortcutKind) -> char {
    match k {
        ShortcutKind::Home => g::HOME,
        ShortcutKind::Desktop => g::SCREEN,
        ShortcutKind::Documents => g::FILE,
        ShortcutKind::Downloads => g::DOWNLOAD,
        ShortcutKind::Pictures => g::PICTURE,
        ShortcutKind::Music => g::HEADPHONES,
        ShortcutKind::Videos => g::PLAY,
    }
}

fn entry_glyph(e: &FsEntry, c: smooth_core::color::Palette) -> (char, Color) {
    if e.kind == EntryKind::Folder {
        return (g::FOLDER, c.accent);
    }
    match e.ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "ico" | "avif" => (g::PICTURE, c.good),
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" => (g::PLAY, c.accent),
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" => (g::HEADPHONES, c.warn),
        "rs" | "js" | "ts" | "tsx" | "jsx" | "py" | "go" | "c" | "cpp" | "h" | "cs" | "toml" | "json" | "yaml" | "yml" | "html" | "css" | "sql" | "sh" | "ps1" => (g::CODE, c.accent),
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" => (g::STASH, c.warn),
        "exe" | "msi" | "appx" | "msix" => (g::APPS, c.text),
        "cur" | "ani" => (g::PICKER, c.accent),
        "txt" | "md" | "log" | "pdf" | "doc" | "docx" => (g::TEXT, c.dim),
        _ => (g::FILE, c.dim),
    }
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let f = &st.files;
    let mut a = ui.p.area();

    // Left sidebar: Shortcuts + Drives.
    let mut nav = a.cut_left(NAV).inset(12.0, 14.0);
    let mut brand = nav.cut_top(40.0);
    brand.cut_left(8.0);
    ui.p.icon(g::FOLDER, brand.cut_left(20.0), 17.0, c.accent);
    brand.cut_left(9.0);
    ui.text(tr("File Explorer"), brand, 15.0, 600, c.text);
    nav.cut_top(4.0);

    ui.text(tr("Quick access"), nav.cut_top(22.0).inset(8.0, 0.0), 11.0, 600, c.faint);
    for sc in &f.shortcuts {
        let r = nav.cut_top(31.0).inset(0.0, 1.0);
        let active = f.path.eq_ignore_ascii_case(&sc.path);
        if active {
            ui.p.fill(r, 9.0, c.well);
        }
        ui.spot(r, &sc.name, 9.0, Act::FilesGo(sc.path.clone())).role = Role::Radio(active);
        let mut q = r.inset(9.0, 0.0);
        ui.p.icon(shortcut_glyph(sc.kind), q.cut_left(16.0), 13.5, if active { c.accent } else { c.dim });
        q.cut_left(9.0);
        ui.text(&sc.name, q, 12.5, if active { 600 } else { 400 }, c.text);
    }

    nav.cut_top(10.0);
    ui.text(tr("Drives"), nav.cut_top(22.0).inset(8.0, 0.0), 11.0, 600, c.faint);
    for d in &f.drives {
        let r = nav.cut_top(if d.total_bytes > 0 { 48.0 } else { 34.0 }).inset(0.0, 2.0);
        let active = f.path.eq_ignore_ascii_case(&d.root);
        if active {
            ui.p.fill(r, 10.0, c.well);
        }
        let name = d.display_name();
        let spot = ui.spot(r, &name, 10.0, Act::FilesGo(d.root.clone()));
        spot.role = Role::Radio(active);
        if !d.ready {
            spot.tip = Some("Drive unavailable".into());
        }
        let mut q = r.inset(9.0, 6.0);
        let mut top = q.cut_top(18.0);
        ui.p.icon(g::DISK, top.cut_left(16.0), 13.5, if !d.ready { c.faint } else if active { c.accent } else { c.dim });
        top.cut_left(8.0);
        ui.text(&name, top, 12.0, if active { 600 } else { 400 }, if d.ready { c.text } else { c.faint });
        if d.total_bytes > 0 {
            q.cut_top(4.0);
            let bar = q.cut_top(4.0);
            ui.p.fill(bar, 2.0, c.track);
            let frac = d.used_fraction();
            let col = if frac > 0.9 { c.bad } else { c.accent };
            ui.p.fill(rect(bar.x, bar.y, (bar.w * frac).max(3.0), 4.0), 2.0, col);
            q.cut_top(3.0);
            ui.text(&format!("{} free of {}", format_bytes(d.free_bytes), format_bytes(d.total_bytes)), q, 10.5, 400, c.faint);
        }
    }

    // Divider between sidebar and main content.
    ui.p.fill(rect(a.x, a.y + 14.0, 1.0, a.h - 28.0), 0.0, c.line);
    let mut main = a.inset(18.0, 14.0);

    // Top bar: nav buttons, breadcrumb/path bar, search, close.
    let mut top = main.cut_top(36.0);
    ui.icon_button(top.cut_right(32.0).center(30.0, 30.0), g::CLOSE, tr("Close"), Act::Close);
    top.cut_right(8.0);

    let search_r = top.cut_right(196.0).center(196.0, 32.0);
    ui.field(search_r, Field::FilesSearch, "Search folder…", Some(g::SEARCH), 12.5);
    if !st.draft(Field::FilesSearch).is_empty() {
        ui.icon_button(rect(search_r.right() - 26.0, search_r.cy() - 11.0, 22.0, 22.0), g::CLOSE, "Clear search", Act::FilesSearchClear);
    }
    top.cut_right(8.0);

    let can_back = f.history.can_back();
    let can_fwd = f.history.can_forward();
    let b_back = ui.icon_button(top.cut_left(30.0).center(28.0, 28.0), g::BACK, "Back (Alt+Left)", if can_back { Act::FilesBack } else { Act::None });
    if !can_back {
        b_back.glow = None;
    }
    let b_fwd = ui.icon_button(top.cut_left(30.0).center(28.0, 28.0), g::RIGHT, "Forward (Alt+Right)", if can_fwd { Act::FilesForward } else { Act::None });
    if !can_fwd {
        b_fwd.glow = None;
    }
    ui.icon_button(top.cut_left(30.0).center(28.0, 28.0), g::UP, "Up (Alt+Up)", Act::FilesUp);
    ui.icon_button(top.cut_left(30.0).center(28.0, 28.0), g::REFRESH, "Refresh (F5)", Act::FilesRefresh);
    top.cut_left(6.0);

    // Breadcrumbs or editable path field.
    let path_r = top.center(top.w, 32.0);
    if f.editing_path {
        ui.field(path_r, Field::FilesPath, r"C:\...", Some(g::FOLDER), 12.5);
    } else {
        ui.p.fill(path_r, 10.0, c.well);
        let mut bc = path_r.inset(8.0, 0.0);
        ui.icon_button(bc.cut_right(26.0).center(24.0, 24.0), g::EDIT, "Edit path (Ctrl+L)", Act::FilesEditPath);
        let crumbs = breadcrumbs(&f.path);
        let max_crumbs = crumbs.len();
        let skip = if max_crumbs > 5 { max_crumbs - 5 } else { 0 };
        if skip > 0 {
            ui.text("… ›", bc.cut_left(24.0), 12.0, 400, c.faint);
        }
        for (idx, cr) in crumbs.iter().enumerate().skip(skip) {
            let is_last = idx + 1 == max_crumbs;
            let w = (ui.p.measure(&cr.label, 12.0, if is_last { 600 } else { 400 }) + 12.0).min(130.0);
            if bc.w < w {
                break;
            }
            let r = bc.cut_left(w).center(w, 24.0);
            ui.spot(r, &cr.path, 6.0, Act::FilesGo(cr.path.clone()));
            ui.center(&cr.label, r, 12.0, if is_last { 600 } else { 400 }, if is_last { c.text } else { c.dim });
            if !is_last && bc.w > 12.0 {
                ui.center("›", bc.cut_left(10.0), 11.0, 400, c.faint);
            }
        }
        if bc.w > 24.0 {
            ui.spot(bc, "Edit path", 6.0, Act::FilesEditPath).glow = None;
        }
    }

    main.cut_top(8.0);

    // Action toolbar: file ops + sort + view toggle.
    let mut bar = main.cut_top(32.0);
    let sel = f.selected_list();
    let has_sel = !sel.is_empty();
    let one_sel = sel.len() == 1;

    let mut add_tool = |label: &str, glyph: char, enabled: bool, act: Act| {
        let w = ui.p.measure(label, 11.5, 600) + 34.0;
        let r = bar.cut_left(w).center(w, 28.0);
        if enabled {
            ui.p.fill(r, 8.0, c.card);
            ui.spot(r, label, 8.0, act);
        } else {
            ui.p.fill(r, 8.0, c.well.alpha(0.55));
        }
        let col = if enabled { c.text } else { c.faint };
        let mut q = r.inset(8.0, 0.0);
        ui.p.icon(glyph, q.cut_left(15.0), 12.5, if enabled { c.dim } else { c.faint });
        q.cut_left(4.0);
        ui.text(label, q, 11.5, 600, col);
        bar.cut_left(5.0);
    };

    add_tool("New", g::ADD, true, Act::FilesNewFolderStart);
    add_tool("Copy", g::COPY, has_sel, if has_sel { Act::FilesCopy(sel.clone()) } else { Act::None });
    add_tool("Cut", g::EDIT, has_sel, if has_sel { Act::FilesCut(sel.clone()) } else { Act::None });
    let paste_lbl = match &f.clipboard {
        Some(cb) => format!("Paste ({})", cb.paths.len()),
        None => "Paste".into(),
    };
    add_tool(&paste_lbl, g::PASTE, f.clipboard.is_some(), if f.clipboard.is_some() { Act::FilesPaste } else { Act::None });
    add_tool("Rename", g::TEXT, one_sel, if one_sel { Act::FilesRenameStart(sel[0].clone()) } else { Act::None });
    add_tool("Delete", g::DELETE, has_sel, if has_sel { Act::FilesDeleteAsk(sel.clone()) } else { Act::None });

    // Right side of toolbar: view mode, hidden toggle, sort pills.
    let v_grid = bar.cut_right(28.0).center(26.0, 26.0);
    if f.view == ViewMode::Grid {
        ui.p.fill(v_grid, 7.0, c.well);
    }
    ui.icon_button(v_grid, g::APPS, "Grid view", Act::FilesView(ViewMode::Grid)).role = Role::Radio(f.view == ViewMode::Grid);
    let v_list = bar.cut_right(28.0).center(26.0, 26.0);
    if f.view == ViewMode::List {
        ui.p.fill(v_list, 7.0, c.well);
    }
    ui.icon_button(v_list, g::TODO, "List view", Act::FilesView(ViewMode::List)).role = Role::Radio(f.view == ViewMode::List);
    bar.cut_right(6.0);
    let hid_r = bar.cut_right(28.0).center(26.0, 26.0);
    if f.show_hidden {
        ui.p.fill(hid_r, 7.0, c.well);
    }
    ui.icon_button(hid_r, g::HIDE, "Show hidden files", Act::FilesToggleHidden).role = Role::Toggle(f.show_hidden);
    bar.cut_right(6.0);
    let info_r = bar.cut_right(28.0).center(26.0, 26.0);
    if f.properties.is_some() {
        ui.p.fill(info_r, 7.0, c.well);
    }
    let prop_target = f.properties.as_ref().map(|_| None).unwrap_or_else(|| sel.first().cloned());
    ui.icon_button(info_r, g::INFO, "Properties", Act::FilesProperties(prop_target));

    main.cut_top(6.0);

    // Inline contextual banners (new folder, rename, delete confirm, progress, error/status).
    if f.new_folder {
        let mut b = main.cut_top(42.0);
        ui.card(b);
        b = b.inset(10.0, 6.0);
        ui.button(b.cut_right(68.0), None, tr("Cancel"), Kind::Normal, Act::FilesEditCancel);
        b.cut_right(6.0);
        ui.button(b.cut_right(72.0), None, "Create", Kind::Primary, Act::FilesNewFolderCommit);
        b.cut_right(8.0);
        ui.field(b, Field::FilesNewFolder, "New folder name", Some(g::FOLDER), 12.5);
        main.cut_top(6.0);
    } else if f.renaming.is_some() {
        let mut b = main.cut_top(42.0);
        ui.card(b);
        b = b.inset(10.0, 6.0);
        ui.button(b.cut_right(68.0), None, tr("Cancel"), Kind::Normal, Act::FilesEditCancel);
        b.cut_right(6.0);
        ui.button(b.cut_right(68.0), None, "Rename", Kind::Primary, Act::FilesRenameCommit);
        b.cut_right(8.0);
        ui.field(b, Field::FilesRename, "New name", Some(g::EDIT), 12.5);
        main.cut_top(6.0);
    } else if let Some(targets) = &f.delete_confirm {
        let mut b = main.cut_top(42.0);
        ui.p.fill(b, 12.0, c.bad.alpha(0.14));
        ui.p.stroke(b, 12.0, 1.0, c.bad.alpha(0.45));
        b = b.inset(12.0, 6.0);
        ui.button(b.cut_right(68.0), None, tr("Cancel"), Kind::Normal, Act::FilesDeleteCancel);
        b.cut_right(6.0);
        ui.button(b.cut_right(112.0), Some(g::DELETE), "Move to Bin", Kind::Primary, Act::FilesDeleteConfirm);
        b.cut_right(8.0);
        let msg = if targets.len() == 1 {
            format!("Move \"{}\" to Recycle Bin?", smooth_core::explorer::file_name(&targets[0]))
        } else {
            format!("Move {} items to Recycle Bin?", targets.len())
        };
        ui.text(&msg, b, 12.5, 600, c.text);
        main.cut_top(6.0);
    }

    if let Some(p) = &f.progress {
        let mut b = main.cut_top(44.0);
        ui.card(b);
        b = b.inset(12.0, 6.0);
        ui.button(b.cut_right(68.0).center(64.0, 26.0), None, tr("Cancel"), Kind::Normal, Act::FilesCancelOp);
        b.cut_right(10.0);
        let mut top_l = b.cut_top(16.0);
        let detail = if p.total_bytes > 0 {
            format!("{} / {}", format_bytes(p.done_bytes), format_bytes(p.total_bytes))
        } else {
            format!("{}/{}", p.done_items, p.total_items)
        };
        ui.right(&detail, top_l.cut_right(120.0), 11.0, 600, c.dim);
        ui.text(&format!("{} {}", p.label, p.current), top_l, 11.5, 600, c.text);
        let track = b.cut_top(12.0);
        let trk = rect(track.x, track.cy() - 2.5, track.w, 5.0);
        ui.p.fill(trk, 2.5, c.track);
        ui.p.fill(rect(trk.x, trk.y, (trk.w * p.fraction()).max(5.0), 5.0), 2.5, c.accent);
        main.cut_top(6.0);
    }

    if let Some(err) = &f.error {
        let mut b = main.cut_top(34.0);
        ui.p.fill(b, 10.0, c.bad.alpha(0.14));
        b = b.inset(12.0, 0.0);
        ui.icon_button(b.cut_right(26.0).center(24.0, 24.0), g::CLOSE, "Dismiss", Act::FilesDismissError);
        ui.text(err, b, 12.0, 600, c.bad);
        main.cut_top(6.0);
    }

    // Footer status bar.
    let mut foot = main.cut_bottom(24.0);
    let vis = f.visible(st.draft(Field::FilesSearch));
    let status_text = if f.searching {
        "Searching…".into()
    } else if let Some(s) = &f.status {
        s.clone()
    } else if let Some(cb) = &f.clipboard {
        let op = if cb.op == ClipboardOp::Cut { "cut" } else { "copied" };
        format!("{} {} · {} items ({op})", vis.len(), if vis.len() == 1 { "item" } else { "items" }, cb.paths.len())
    } else if !sel.is_empty() {
        format!("{} items · {} selected", vis.len(), sel.len())
    } else {
        format!("{} {}", vis.len(), if vis.len() == 1 { "item" } else { "items" })
    };
    ui.right("F2 Rename · Del Bin · Ctrl+C/X/V · Ctrl+F Search", foot.cut_right(280.0), 10.5, 400, c.faint);
    ui.text(&status_text, foot, 11.5, 400, c.dim);
    main.cut_bottom(4.0);

    // Optional Properties drawer on the right.
    if let Some(prop_path) = &f.properties {
        let drawer = main.cut_right(PROPS_W);
        main.cut_right(10.0);
        draw_properties(ui, drawer, prop_path);
    }

    // List view column headers (clickable to sort).
    if f.view == ViewMode::List {
        let mut hdr = main.cut_top(26.0).inset(10.0, 0.0);
        let arrow = |k: SortKey| {
            if f.sort_key == k {
                if f.sort_order == SortOrder::Asc { " ↑" } else { " ↓" }
            } else {
                ""
            }
        };
        let sz_r = hdr.cut_right(82.0);
        ui.spot(sz_r, "Sort by size", 6.0, Act::FilesSort(SortKey::Size));
        ui.right(&format!("Size{}", arrow(SortKey::Size)), sz_r, 11.0, 600, c.faint);
        let ty_r = hdr.cut_right(88.0);
        ui.spot(ty_r, "Sort by type", 6.0, Act::FilesSort(SortKey::Type));
        ui.text(&format!("Type{}", arrow(SortKey::Type)), ty_r, 11.0, 600, c.faint);
        let md_r = hdr.cut_right(124.0);
        ui.spot(md_r, "Sort by modified", 6.0, Act::FilesSort(SortKey::Modified));
        ui.text(&format!("Modified{}", arrow(SortKey::Modified)), md_r, 11.0, 600, c.faint);
        hdr.cut_left(26.0);
        ui.spot(hdr, "Sort by name", 6.0, Act::FilesSort(SortKey::Name));
        ui.text(&format!("Name{}", arrow(SortKey::Name)), hdr, 11.0, 600, c.faint);
        ui.p.fill(rect(main.x, main.y, main.w, 1.0), 0.0, c.line);
        main.cut_top(2.0);
    }

    let total_h = if f.view == ViewMode::List {
        (vis.len() as f32 * ROW_H).max(main.h)
    } else {
        (vis.len().div_ceil(GRID_COLS) as f32 * GRID_H).max(main.h)
    };
    ui.out.body = Some((main, total_h));
}

pub fn body(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let f = &st.files;
    let mut a = ui.p.area();

    if f.loading {
        ui.empty(a, g::REFRESH, "Loading…", &f.path);
        return;
    }
    let vis = f.visible(st.draft(Field::FilesSearch));
    if vis.is_empty() {
        let sub = if !st.draft(Field::FilesSearch).is_empty() {
            "No matching files or folders"
        } else {
            "This folder is empty"
        };
        ui.spot(a, "Folder background", 0.0, Act::FilesClearSelection).alt = Act::Open(What::Menu(Menu::ExplorerBg));
        ui.empty(a, g::FOLDER, sub, &f.path);
        return;
    }
    let entries = f.active_entries();
    let is_cut = |p: &str| {
        f.clipboard.as_ref().is_some_and(|cb| cb.op == ClipboardOp::Cut && cb.paths.iter().any(|x| x == p))
    };

    if f.view == ViewMode::List {
        for idx in vis {
            let e = &entries[idx];
            let r = a.cut_top(ROW_H).inset(2.0, 1.5);
            let selected = f.selected.contains(&e.path);
            if selected {
                ui.p.fill(r, 9.0, c.accent.alpha(0.20));
                ui.p.stroke(r, 9.0, 1.0, c.accent.alpha(0.55));
            }
            let s = ui.spot(r, &e.name, 9.0, Act::FilesSelect(e.path.clone(), false));
            s.alt = Act::Open(What::Menu(Menu::ExplorerEntry(e.path.clone())));
            let mut q = r.inset(8.0, 0.0);
            let (gl, gc) = entry_glyph(e, c);
            let op = if is_cut(&e.path) || e.hidden { 0.5 } else { 1.0 };
            ui.p.icon(gl, q.cut_left(20.0), 15.0, gc.alpha(op));
            q.cut_left(6.0);
            // Right-side columns
            let size_s = if e.kind == EntryKind::Folder { "—".into() } else { format_bytes(e.size) };
            ui.right(&size_s, q.cut_right(82.0), 11.5, 400, c.faint);
            ui.text(file_category(&e.ext, e.kind), q.cut_right(88.0), 11.5, 400, c.faint);
            ui.text(&format_modified(e.modified), q.cut_right(124.0), 11.5, 400, c.faint);
            // Quick open button on row end for single-click navigation
            let open_r = q.cut_right(26.0).center(22.0, 22.0);
            ui.icon_button(open_r, g::WINDOW, tr("Open"), Act::FilesOpen(e.path.clone()));
            ui.text(&e.name, q, 12.5, if selected { 600 } else { 400 }, c.text.alpha(op));
        }
    } else {
        for chunk in vis.chunks(GRID_COLS) {
            let row = a.cut_top(GRID_H);
            for (idx, cell) in chunk.iter().zip(row.columns(GRID_COLS, 8.0)) {
                let e = &entries[*idx];
                let r = cell.inset(0.0, 4.0);
                let selected = f.selected.contains(&e.path);
                ui.p.fill(r, 12.0, if selected { c.accent.alpha(0.20) } else { c.card });
                if selected {
                    ui.p.stroke(r, 12.0, 1.0, c.accent.alpha(0.55));
                }
                let s = ui.spot(r, &e.name, 12.0, Act::FilesOpen(e.path.clone()));
                s.alt = Act::Open(What::Menu(Menu::ExplorerEntry(e.path.clone())));
                let (gl, gc) = entry_glyph(e, c);
                let op = if is_cut(&e.path) || e.hidden { 0.5 } else { 1.0 };
                let mut q = r.inset(8.0, 10.0);
                ui.p.icon(gl, q.cut_top(34.0), 26.0, gc.alpha(op));
                ui.center(&e.name, q.cut_top(20.0), 12.0, if selected { 600 } else { 400 }, c.text.alpha(op));
                let meta = if e.kind == EntryKind::Folder { file_category(&e.ext, e.kind).into() } else { format_bytes(e.size) };
                ui.center(&meta, q, 10.5, 400, c.faint);
            }
        }
    }
    if a.h > 24.0 {
        ui.spot(a, "Folder background", 0.0, Act::FilesClearSelection).alt = Act::Open(What::Menu(Menu::ExplorerBg));
    }
}

fn draw_properties(ui: &mut Ui, mut r: Rect, path: &str) {
    let c = ui.c;
    ui.card(r);
    r = r.inset(14.0, 14.0);
    let mut head = r.cut_top(26.0);
    ui.icon_button(head.cut_right(26.0).center(24.0, 24.0), g::CLOSE, tr("Close"), Act::FilesProperties(None));
    ui.text(tr("Properties"), head, 14.0, 600, c.text);
    r.cut_top(10.0);

    let entry = ui.st.files.entry(path);
    let name = entry.map(|e| e.name.clone()).unwrap_or_else(|| smooth_core::explorer::file_name(path));
    let (gl, gc) = entry.map(|e| entry_glyph(e, c)).unwrap_or((g::FILE, c.dim));
    ui.p.icon(gl, r.cut_top(42.0), 32.0, gc);
    ui.center(&name, r.cut_top(22.0), 13.0, 600, c.text);
    r.cut_top(10.0);

    let mut kv = |k: &str, v: &str| {
        let mut row = r.cut_top(22.0);
        ui.text(k, row.cut_left(68.0), 11.0, 600, c.faint);
        ui.text(v, row, 11.5, 400, c.dim);
    };
    if let Some(e) = entry {
        kv("Type", file_category(&e.ext, e.kind));
        let sz_s = if e.kind == EntryKind::Folder { "Folder".to_string() } else { format_bytes(e.size) };
        kv("Size", &sz_s);
        kv("Modified", &format_modified(e.modified));
        let mut flags = Vec::new();
        if e.readonly { flags.push("Read-only"); }
        if e.hidden { flags.push("Hidden"); }
        let flags_s = if flags.is_empty() { "Normal".to_string() } else { flags.join(", ") };
        kv("Flags", &flags_s);
    }
    r.cut_top(6.0);
    ui.text("Location", r.cut_top(16.0), 11.0, 600, c.faint);
    ui.p.text(path, r.cut_top(54.0), smooth_compose::TextStyle { size: 11.0, weight: 400, align: Align::Left, color: c.dim, wrap: true });
    r.cut_top(10.0);
    ui.button(r.cut_top(30.0), Some(g::COPY), tr("Copy the path"), Kind::Normal, Act::Copy(path.into()));
    r.cut_top(6.0);
    ui.button(r.cut_top(30.0), Some(g::INFO), "Windows Details…", Kind::Normal, Act::FilesPropertiesNative(path.into()));
}
