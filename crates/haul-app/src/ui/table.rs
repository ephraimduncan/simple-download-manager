//! Downloads table: toolbar, sortable column header, and rows grouped by state and day.

use haul_core::Download;
use haul_core::format::{format_bytes, format_eta_short, format_speed, format_time_hm};
use haul_core::model::DownloadSource;
use haul_core::state::download::DownloadState;
use haul_engine::EngineCommand;
use rune::tok::motion;
use rune::{
    Align, Cursor, El, HelpKey, InputMode, PointerPress, PopupItem, PopupMenu, ScrollSpec, TextEdit,
    Transition, col, el, row, text, text_input,
};

use crate::app_state::{HaulState, SidebarFilter, SortColumn};
use crate::icons::{self, CLOSE, PLUS_16, RETRY, SEARCH, SIDEBAR_LEFT, SIDEBAR_RIGHT};
use crate::theme::{Palette, ty};
use crate::ui::drawer::{failure_copy, failure_label};
use crate::ui::widgets::{Fill, divider, haul_bar, icon_btn, primary_btn, secondary_btn};

pub fn table_pane(s: &HaulState, pane_w: f32, p: Palette) -> El {
    let cols = Cols::for_width(pane_w - 40.0);

    col()
        .key("main/pane")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .hold_landing_width()
        .child(toolbar(s, pane_w, p))
        .child(col().key("table/header-wrap").w_full().child(column_header(s, cols, p)).child(divider(p)))
        .child(
            col()
                .key("table/scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body(s, cols, p)),
        )
}

fn toolbar(s: &HaulState, pane_w: f32, p: Palette) -> El {
    let drawer_open = s.drawer_open && s.selected_download().is_some();
    let mut bar = row().key("main/toolbar").w_full().h(52.0).px(20.0).gap(6.0).center_y().window_drag();

    if !s.sidebar_open {
        bar = bar
            .child(el().w(68.0).h(12.0).transition(Transition::none()))
            .child(
                icon_btn("main/show-sidebar", &SIDEBAR_LEFT, 16.0, 28.0, p.faint, false, "Show sidebar", p, |s, tx| {
                    tx.motion(motion::GLIDE);
                    s.sidebar_open = true;
                })
                .transition(Transition::none()),
            );
    }

    let query_empty = s.search_edit.text.is_empty();
    let mut search = row()
        .key("main/search-box")
        .w(if pane_w < 640.0 { 160.0 } else { 220.0 })
        .h(28.0)
        .pl(9.0)
        .pr(if query_empty { 9.0 } else { 4.0 })
        .gap(6.0)
        .radius(14.0)
        .continuous_corners()
        .fill(p.side)
        .border(0.5, p.line)
        .focus_within_ring(3.0, 0.0, p.accent.alpha(0.4))
        .center_y()
        .no_window_drag()
        .child(icons::glyph(&SEARCH, 12.0, p.faint))
        .child(
            text_input(&s.search_edit, ty::BODY)
                .key("main/search-input")
                .label("Search downloads")
                .single_line()
                .grow(1.0)
                .min_w(0.0)
                .h(20.0)
                .align_y(Align::Center)
                .color(p.ink)
                .placeholder("Search", p.faint)
                .caret(p.accent, p.accent_soft)
                .input_mode(InputMode::Search)
                .on_edit(|s: &mut HaulState| &mut s.search_edit),
        );
    if !query_empty {
        search = search.child(icon_btn("main/search-clear", &CLOSE, 10.0, 20.0, p.faint, false, "Clear search", p, |s, tx| {
            s.search_edit = TextEdit::new("");
            tx.focus("main/search-input", false);
        }));
    }

    let drawer_help = if drawer_open { "Hide details" } else { "Show details" };
    bar.child(text(s.filter.title(&s.settings).to_owned()).grow(1.0).min_w(0.0).truncate().font(ty::TITLE).color(p.ink))
        .child(
            icon_btn("main/add-btn", &PLUS_16, 16.0, 28.0, p.muted, false, "Add download", p, |s, tx| {
                open_add_from_clipboard(s, tx)
            })
            .help_keys([HelpKey::cmd(), "N".into()]),
        )
        .child(search)
        .child(
            icon_btn("main/drawer-btn", &SIDEBAR_RIGHT, 16.0, 28.0, if drawer_open { p.ink } else { p.muted }, drawer_open, drawer_help, p, |s, tx| {
                s.toggle_drawer(tx)
            })
            .help_keys([HelpKey::cmd(), "I".into()]),
        )
}

/// Opens Add Download, filling in a link from the clipboard when there is one.
pub fn open_add_from_clipboard(s: &mut HaulState, tx: &mut rune::Tx) {
    if s.engine.is_none() {
        s.open_add_download_modal(None, false, tx);
        return;
    }
    tx.read_clipboard(|s: &mut HaulState, content, tx| {
        let clip = content.text().trim().to_owned();
        match haul_core::state::clipboard::classify_clipboard_link(&clip) {
            Some((url, _)) => s.open_add_download_modal(Some(url), true, tx),
            None => s.open_add_download_modal(None, false, tx),
        }
    });
}

/// Column widths for the space the table has. Narrower tiers drop the least useful columns so
/// names keep at least about 240 pt.
#[derive(Clone, Copy)]
struct Cols {
    size: Option<f32>,
    progress: f32,
    bar: f32,
    speed: Option<f32>,
    time_left: Option<f32>,
    added: Option<f32>,
}

impl Cols {
    fn for_width(w: f32) -> Self {
        if w >= 800.0 {
            Self { size: Some(80.0), progress: 160.0, bar: 112.0, speed: Some(84.0), time_left: Some(72.0), added: Some(56.0) }
        } else if w >= 660.0 {
            Self { size: Some(80.0), progress: 140.0, bar: 92.0, speed: Some(84.0), time_left: None, added: Some(56.0) }
        } else if w >= 540.0 {
            Self { size: Some(72.0), progress: 124.0, bar: 76.0, speed: None, time_left: None, added: Some(56.0) }
        } else {
            Self { size: None, progress: 112.0, bar: 64.0, speed: None, time_left: None, added: None }
        }
    }
}

fn column_header(s: &HaulState, cols: Cols, p: Palette) -> El {
    let sort_btn = |key: &'static str, title: &'static str, kind: SortColumn, width: Option<f32>| {
        let active = s.sort_col == kind;
        let label = text(title).font(ty::LABEL_MED).color(if active { p.ink } else { p.muted }).a11y_hidden();
        let arrow = text(if s.sort_desc { "↓" } else { "↑" }).font(ty::LABEL_MED).color(p.ink).a11y_hidden();
        let mut b = row()
            .key(key)
            .role("button")
            .label(title)
            .sorted(active.then_some(!s.sort_desc))
            .focusable(true)
            .keyboard_focus_only()
            .cursor(Cursor::Pointer)
            .h(28.0)
            .gap(3.0)
            .center_y()
            .on_press(move |s: &mut HaulState| {
                if s.sort_col == kind {
                    s.sort_desc = !s.sort_desc;
                } else {
                    s.sort_col = kind;
                    s.sort_desc = true;
                }
            });
        // Right-aligned columns put the arrow before the title so the title keeps its edge.
        b = match (width, active) {
            (None, true) => b.child(label).child(arrow),
            (None, false) => b.child(label),
            (Some(_), true) => b.justify_end().child(arrow).child(label),
            (Some(_), false) => b.justify_end().child(label),
        };
        match width {
            Some(w) => b.w(w),
            None => b.grow(1.0).min_w(0.0),
        }
    };

    let mut r = row()
        .key("table/header")
        .w_full()
        .h(28.0)
        .px(20.0)
        .gap(12.0)
        .center_y()
        .child(el().w(16.0))
        .child(sort_btn("col/name", "Name", SortColumn::Name, None));
    if let Some(w) = cols.size {
        r = r.child(sort_btn("col/size", "Size", SortColumn::Size, Some(w)));
    }
    r = r.child(sort_btn("col/progress", "Progress", SortColumn::Progress, Some(cols.progress)));
    if let Some(w) = cols.speed {
        r = r.child(sort_btn("col/speed", "Speed", SortColumn::Speed, Some(w)));
    }
    if let Some(w) = cols.time_left {
        r = r.child(text("Time left").w(w).align(Align::End).font(ty::LABEL_MED).color(p.muted));
    }
    if let Some(w) = cols.added {
        r = r.child(sort_btn("col/added", "Added", SortColumn::Added, Some(w)));
    }
    r
}

fn body(s: &HaulState, cols: Cols, p: Palette) -> El {
    let mut body = col()
        .key("table/body")
        .role("listbox")
        .label("Downloads")
        .w_full()
        .px(10.0)
        .pb(16.0)
        .instant_changes();

    let groups = s.grouped_rows();
    if groups.is_empty() {
        return body.child(empty_state(s, p));
    }
    for (i, group) in groups.into_iter().enumerate() {
        body = body.child(
            row()
                .key(format!("group/{}", group.title))
                .w_full()
                .h(if i == 0 { 30.0 } else { 38.0 })
                .pb(5.0)
                .px(10.0)
                .gap(6.0)
                .items_end()
                .child(text(group.title.clone()).font(ty::META_SEMI).color(p.muted))
                .child(text(group.count.to_string()).font(ty::META_NUM).color(p.muted)),
        );
        for id in group.rows {
            if let Some(dl) = s.downloads.iter().find(|d| d.id == id) {
                body = body.child(download_row(dl, s.selected_id == Some(id), cols, p));
            }
        }
    }
    body
}

fn empty_state(s: &HaulState, p: Palette) -> El {
    let query = s.search_edit.text.trim();
    let (title, hint): (String, Option<&str>) = if !query.is_empty() {
        (format!("No downloads match “{query}”"), None)
    } else {
        match &s.filter {
            SidebarFilter::All => ("No downloads yet".into(), Some("Copy a link and press ⌘N, or drop a .torrent file here.")),
            SidebarFilter::Downloading => ("Nothing downloading".into(), None),
            SidebarFilter::Queued => ("Nothing waiting".into(), None),
            SidebarFilter::Finished => ("No finished downloads".into(), None),
            SidebarFilter::Failed => ("No failed downloads".into(), None),
            SidebarFilter::Category(c) => (format!("No {} downloads", c.label().to_lowercase()), None),
            SidebarFilter::Queue(id) => {
                let name = s.settings.queue_by_id(id).map_or("This queue", |q| q.name.as_str());
                (format!("{name} is empty"), None)
            }
        }
    };

    let mut block = col()
        .key("table/empty")
        .w_full()
        .pt(96.0)
        .items_center()
        .gap(4.0)
        .child(text(title).max_lines(2).align(Align::Center).font(ty::BODY_MED).color(p.ink));
    if let Some(h) = hint {
        block = block.child(text(h).align(Align::Center).font(ty::META).color(p.muted));
    }
    if !query.is_empty() {
        block = block.child(el().h(8.0)).child(secondary_btn("table/clear-search", None, "Clear search", p, |s, tx| {
            s.search_edit = TextEdit::new("");
            tx.focus("main/search-input", false);
        }));
    } else if s.filter == SidebarFilter::All {
        block = block.child(el().h(8.0)).child(primary_btn("table/add-first", "Add download…", p, false, |s, tx| {
            open_add_from_clipboard(s, tx)
        }));
    }
    block
}

fn download_row(dl: &Download, selected: bool, cols: Cols, p: Palette) -> El {
    let id = dl.id;
    let is_finished = matches!(dl.state, DownloadState::Finished);
    let file_path = dl.file_path.clone();

    let status = |label: String, color| {
        text(label).w(cols.progress).align(Align::End).truncate().font(ty::BODY).color(color)
    };
    let progress_cell = match &dl.state {
        DownloadState::Downloading { .. } if dl.total_bytes.is_none() => {
            status(format_bytes(dl.downloaded_bytes), p.muted)
        }
        DownloadState::Downloading { .. } => row()
            .w(cols.progress)
            .gap(8.0)
            .center_y()
            .justify_end()
            .child(haul_bar(Fill::Fraction(dl.progress_fraction()), p.accent, 4.0, p).w(cols.bar))
            .child(text(format!("{}%", dl.progress_pct())).w(34.0).align(Align::End).font(ty::NUM).color(p.muted)),
        DownloadState::Probing { .. } => status("Connecting…".into(), p.muted),
        DownloadState::Verifying { .. } => status("Verifying…".into(), p.muted),
        DownloadState::Queued { starts_at: Some(t) } => status(format!("Starts at {}", t.format_short()), p.muted),
        DownloadState::Queued { starts_at: None } => status("Waiting".into(), p.muted),
        DownloadState::Paused => status(format!("Paused at {}%", dl.progress_pct()), p.muted),
        DownloadState::Failed { reason, stopped_pct, expired_link } => {
            let help = if *expired_link { "Refresh link" } else { "Retry" };
            row()
                .w(cols.progress)
                .gap(4.0)
                .center_y()
                .justify_end()
                .child(icon_btn(format!("row/retry/{id}"), &RETRY, 12.0, 22.0, p.muted, false, help, p, move |s, tx| {
                    s.retry_download(id, tx)
                }))
                .child(
                    text(failure_label(*stopped_pct, *expired_link))
                        .min_w(0.0)
                        .truncate()
                        .font(ty::BODY)
                        .color(p.danger)
                        .help(failure_copy(reason, *expired_link)),
                )
        }
        DownloadState::Seeding { ratio } => status(format!("Seeding · ratio {ratio:.1}"), p.accent),
        DownloadState::RefreshingLink { .. } => status("Refreshing link…".into(), p.muted),
        DownloadState::Cancelled => status("Cancelled".into(), p.muted),
        DownloadState::Finished => el().w(cols.progress),
    };

    let num = |value: String, w: f32| text(value).w(w).align(Align::End).truncate().font(ty::NUM).color(p.muted);

    let mut r = row()
        .key(format!("row/{id}"))
        .role("option")
        .label(dl.name.clone())
        .checked(selected)
        .w_full()
        .h(28.0)
        .px(10.0)
        .gap(12.0)
        .radius(6.0)
        .continuous_corners()
        .center_y()
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut HaulState| s.selected_id = Some(id))
        .on_double_press_tx(move |s: &mut HaulState, tx| {
            s.selected_id = Some(id);
            if is_finished {
                let _ = tx.open_path(&file_path);
            } else if !s.drawer_open {
                s.toggle_drawer(tx);
            }
        })
        .on_secondary_press(move |s: &mut HaulState, pt: PointerPress, tx| {
            s.selected_id = Some(id);
            if let Some(cur) = s.downloads.iter().find(|d| d.id == id) {
                tx.popup_menu(row_menu(cur), pt, move |s: &mut HaulState, picked, tx| run_row_action(s, id, picked, tx));
            }
        })
        .child(row().w(16.0).center().child(icons::glyph(icons::category_icon(dl.category), 12.0, p.faint)))
        .child(
            text(dl.name.clone())
                .grow(1.0)
                .min_w(0.0)
                .truncate_middle()
                .help_when_truncated(dl.name.clone())
                .font(ty::BODY)
                .color(p.ink),
        );
    if let Some(w) = cols.size {
        r = r.child(num(dl.total_bytes.map(format_bytes).unwrap_or_default(), w));
    }
    r = r.child(progress_cell);
    if let Some(w) = cols.speed {
        let speed = match dl.state {
            DownloadState::Downloading { .. } if dl.speed_bps == 0 => "Stalled".to_owned(),
            DownloadState::Downloading { .. } => format_speed(dl.speed_bps),
            _ => String::new(),
        };
        r = r.child(num(speed, w));
    }
    if let Some(w) = cols.time_left {
        let eta = if dl.is_active() { dl.eta_seconds().map(format_eta_short).unwrap_or_default() } else { String::new() };
        r = r.child(num(eta, w));
    }
    if let Some(w) = cols.added {
        r = r.child(num(format_time_hm(dl.added_at), w));
    }
    if selected { r.fill(p.selected) } else { r.hover(p.hover) }
}

/// The context menu for one download, offering only what applies to its state.
pub fn row_menu(dl: &Download) -> PopupMenu {
    let is_http = matches!(dl.source, DownloadSource::Http { .. });
    let mut menu = PopupMenu::new();
    menu = match &dl.state {
        DownloadState::Downloading { .. } | DownloadState::Probing { .. } => menu.item(PopupItem::new("pause", "Pause")),
        DownloadState::Paused | DownloadState::Cancelled => menu.item(PopupItem::new("resume", "Resume")),
        DownloadState::Queued { .. } => menu.item(PopupItem::new("resume", "Start Now")),
        DownloadState::Failed { expired_link: true, .. } => menu.item(PopupItem::new("refresh", "Refresh Link…")),
        DownloadState::Failed { .. } => menu.item(PopupItem::new("retry", "Retry")),
        DownloadState::Finished | DownloadState::Seeding { .. } => {
            menu.item(PopupItem::new("open", "Open")).item(PopupItem::new("reveal", "Show in Finder"))
        }
        DownloadState::Verifying { .. } | DownloadState::RefreshingLink { .. } => menu,
    };
    menu = menu.separator();
    if is_http && matches!(dl.state, DownloadState::Finished) {
        menu = menu.item(PopupItem::new("sha256", "Verify Checksum"));
    } else if is_http && !matches!(dl.state, DownloadState::Failed { expired_link: true, .. }) {
        menu = menu.item(PopupItem::new("refresh", "Refresh Link…"));
    }
    menu.item(PopupItem::new("copy", if is_http { "Copy Link" } else { "Copy Magnet Link" }))
        .separator()
        .item(PopupItem::new("remove", "Remove from List"))
}

pub fn run_row_action(s: &mut HaulState, id: haul_core::DownloadId, picked: Option<&str>, tx: &mut rune::Tx) {
    let Some(d) = s.downloads.iter().find(|x| x.id == id).cloned() else {
        return;
    };
    match picked {
        Some("pause") => s.send_engine(EngineCommand::Pause(id)),
        Some("resume") => s.send_engine(EngineCommand::Resume(id)),
        Some("retry") => s.retry_download(id, tx),
        Some("open") => {
            let _ = tx.open_path(&d.file_path);
        }
        Some("reveal") => {
            let _ = tx.reveal_path(&d.file_path);
        }
        Some("refresh") => s.open_refresh_link_modal(id, tx),
        Some("sha256") => s.send_engine(EngineCommand::VerifySha256 { id, expected: None }),
        Some("copy") => tx.copy(d.source.primary_uri()),
        Some("remove") => s.request_remove(id),
        _ => {}
    }
}