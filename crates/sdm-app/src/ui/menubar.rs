//! Menu bar panel: active downloads with progress, then Pause All and Open Simple Download Manager.

use sdm_core::format::{format_eta_left, format_speed};
use sdm_core::state::download::DownloadState;
use rune::{Cursor, Cx, El, Spring, col, el, row, text};

use crate::app_state::AppState;
use crate::icons;
use crate::theme::{Palette, ty};
use crate::ui::widgets::{Fill, divider, progress_bar};

const MAX_ROWS: usize = 5;

pub fn menubar_view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let p = Palette::of(s.is_dark(cx.system_dark()));
    let active = s.active_downloads();
    let count = active.len();
    let failed = s.count_failed();

    let title = if s.paused_all {
        "Paused".to_owned()
    } else if count == 0 {
        "No active downloads".to_owned()
    } else {
        format!("{count} downloading")
    };
    let speed = if s.total_speed_bps > 0 && !s.paused_all { format_speed(s.total_speed_bps) } else { String::new() };

    let mut panel = col()
        .key("menubar/panel")
        .w_full()
        // 5 pt around the rows keeps their 6 pt corners concentric with the 12 pt panel.
        .padding(5.0)
        .child(
            row()
                .w_full()
                .h(30.0)
                .px(9.0)
                .center_y()
                .child(text(title).grow(1.0).font(ty::BODY_SEMI).color(p.ink))
                .child(text(speed).font(ty::META_NUM).color(p.muted)),
        );

    for dl in active.iter().take(MAX_ROWS) {
        let pct = dl.progress_pct();
        let meta = match (&dl.state, dl.eta_seconds()) {
            (DownloadState::Paused, _) => format!("{pct}% · paused"),
            (_, Some(eta)) => format!("{pct}% · {}", format_eta_left(eta)),
            (_, None) => format!("{pct}%"),
        };
        let id = dl.id;
        panel = panel.child(
            menu_row(format!("menubar/item/{id}"), format!("{}, {pct}%", dl.name), p, move |s, tx| {
                s.selected_id = Some(id);
                s.drawer_open = true;
                open_main(s, tx);
            })
            .py(6.0)
            .gap(8.0)
            .items_start()
            .child(row().h(18.0).center_y().child(icons::glyph(icons::category_icon(dl.category), 12.0, p.faint)))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(5.0)
                    .child(text(dl.name.clone()).w_full().truncate_middle().font(ty::BODY).color(p.ink).a11y_hidden())
                    .child(
                        row()
                            .w_full()
                            .gap(8.0)
                            .center_y()
                            .child(progress_bar(Fill::Fraction(dl.progress_fraction()), p.accent, 4.0, p).grow(1.0).min_w(0.0))
                            .child(text(meta).font(ty::LABEL_NUM).color(p.muted).a11y_hidden()),
                    ),
            ),
        );
    }
    if count > MAX_ROWS {
        panel = panel.child(
            row().w_full().h(24.0).px(9.0).center_y().child(text(format!("and {} more", count - MAX_ROWS)).font(ty::META).color(p.muted)),
        );
    }
    if failed > 0 {
        let label = if failed == 1 { "1 download failed".to_owned() } else { format!("{failed} downloads failed") };
        panel = panel.child(
            menu_row("menubar/failed", label.clone(), p, |s, tx| {
                s.filter = crate::app_state::SidebarFilter::Failed;
                open_main(s, tx);
            })
            .h(28.0)
            .child(text(label).font(ty::BODY).color(p.danger).a11y_hidden()),
        );
    }

    panel = panel.child(el().h(5.0)).child(divider(p)).child(el().h(5.0));
    if count > 0 || s.paused_all {
        let label = if s.paused_all { "Resume All" } else { "Pause All" };
        panel = panel.child(
            menu_row("menubar/pause-all", label.into(), p, |s, _| s.toggle_pause_all())
                .h(28.0)
                .child(text(label).grow(1.0).font(ty::BODY).color(p.ink).a11y_hidden())
                .child(text("⌥⌘P").font(ty::META).color(p.muted).a11y_hidden()),
        );
    }
    panel = panel.child(
        menu_row("menubar/open-app", "Open Simple Download Manager".into(), p, open_main)
            .h(28.0)
            .child(text("Open Simple Download Manager").grow(1.0).font(ty::BODY).color(p.ink).a11y_hidden()),
    );

    el().key("menubar/root")
        .w_full()
        .radius(12.0)
        .continuous_corners()
        .fill(p.raised)
        .motion(Spring::NONE)
        .child(panel)
}

/// A menu item: an inset, rounded highlight on hover, like a native menu.
fn menu_row(key: impl Into<String>, label: String, p: Palette, on_press: impl Fn(&mut AppState, &mut rune::Tx) + 'static) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .keyboard_focus_only()
        .cursor(Cursor::Pointer)
        .w_full()
        .px(9.0)
        .radius(6.0)
        .continuous_corners()
        .center_y()
        .hover(p.hover)
        .press(p.selected)
        .on_press_tx(on_press)
}

fn open_main(s: &mut AppState, tx: &mut rune::Tx) {
    if let Some(ref mw) = s.main_window {
        mw.open();
        mw.focus();
    }
    s.menubar_open = false;
    tx.close_window();
}
