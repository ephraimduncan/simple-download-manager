//! Floating sidebar: library filters, categories and queues, with live speed and free space
//! in the footer.

use haul_core::CategoryId;
use haul_core::format::{format_bytes, format_eta_short, format_speed};
use rune::tok::motion;
use rune::{Color, Cursor, El, HelpKey, Icon, ScrollSpec, Shadow, col, el, row, spacer, text};

use crate::app_state::{HaulState, SidebarFilter};
use crate::icons::{
    self, ALERT_CIRCLE, CHECK_CIRCLE, CLOCK, DOWNLOAD_12, DOWNLOADING, MOON, PAUSE, PLAY, PLUS_12,
    QUEUE_LIST, SIDEBAR_LEFT,
};
use crate::theme::{Palette, ty};
use crate::ui::widgets::{divider, icon_btn};
use crate::ui::{SIDEBAR_INSET, WINDOW_RADIUS};

/// Concentric with the window corner, which sits `SIDEBAR_INSET` outside the sidebar's.
const RADIUS: f32 = WINDOW_RADIUS - SIDEBAR_INSET;

pub fn sidebar_view(s: &HaulState, width: f32, p: Palette) -> El {
    let top_bar = row()
        .key("sidebar/top")
        .w_full()
        .h(36.0)
        .pl(14.0)
        .pr(6.0)
        .center_y()
        .justify_between()
        .window_drag()
        // The window's traffic lights sit in this space.
        .child(el().w(68.0).h(12.0))
        .child(icon_btn("sidebar/toggle", &SIDEBAR_LEFT, 16.0, 28.0, p.faint, false, "Hide sidebar", p, |s, tx| {
            tx.motion(motion::GLIDE_EXIT);
            s.sidebar_open = false;
        }));

    let filter = |f: SidebarFilter| s.filter == f;
    let mut nav = col()
        .key("sidebar/nav")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(8.0)
        .pt(6.0)
        .pb(8.0)
        .gap(1.0)
        .scroll(ScrollSpec::default())
        .child(nav_row("nav/all", &DOWNLOAD_12, "All downloads", s.count_all(), None, filter(SidebarFilter::All), p, |s| {
            s.filter = SidebarFilter::All
        }))
        .child(nav_row("nav/downloading", &DOWNLOADING, "Downloading", s.count_downloading(), None, filter(SidebarFilter::Downloading), p, |s| {
            s.filter = SidebarFilter::Downloading
        }))
        .child(nav_row("nav/queued", &CLOCK, "Queued", s.count_queued(), None, filter(SidebarFilter::Queued), p, |s| {
            s.filter = SidebarFilter::Queued
        }))
        .child(nav_row("nav/finished", &CHECK_CIRCLE, "Finished", s.count_finished(), None, filter(SidebarFilter::Finished), p, |s| {
            s.filter = SidebarFilter::Finished
        }))
        .child(nav_row(
            "nav/failed",
            &ALERT_CIRCLE,
            "Failed",
            s.count_failed(),
            (s.count_failed() > 0).then_some(p.danger),
            filter(SidebarFilter::Failed),
            p,
            |s| s.filter = SidebarFilter::Failed,
        ))
        .child(section_header("Categories", None, p));

    for cat in CategoryId::BUILTIN {
        nav = nav.child(nav_row(
            format!("nav/cat/{cat:?}"),
            icons::category_icon(cat),
            cat.label(),
            s.count_category(cat),
            None,
            filter(SidebarFilter::Category(cat)),
            p,
            move |s| s.filter = SidebarFilter::Category(cat),
        ));
    }

    let add_queue = icon_btn("sidebar/add-queue", &PLUS_12, 12.0, 24.0, p.faint, false, "New queue", p, |s, tx| {
        s.open_add_queue_modal(tx)
    });
    nav = nav.child(section_header("Queues", Some(add_queue), p));
    for q in &s.settings.queues {
        let qid = q.id.clone();
        let ic = if q.overnight_icon { &MOON } else { &QUEUE_LIST };
        nav = nav.child(nav_row(
            format!("nav/queue/{}", q.id),
            ic,
            &q.name,
            s.count_queue(&q.id),
            None,
            s.filter == SidebarFilter::Queue(q.id.clone()),
            p,
            move |s| s.filter = SidebarFilter::Queue(qid.clone()),
        ));
    }

    let panel = col()
        .key("sidebar")
        .w(width)
        .h_full()
        .radius(RADIUS)
        .continuous_corners()
        .clip_rounded(RADIUS)
        .fill(p.side)
        .border(0.5, p.panel_ring)
        .child(top_bar)
        .child(nav)
        .child(divider(p))
        .child(footer(s, p));
    if p.dark {
        return panel;
    }
    let ink = |a: u8| Color { a: f32::from(a) / 255.0, ..p.ink };
    panel
        .box_shadow(Shadow { x: 0.0, y: 1.0, blur: 3.0, spread: 0.0, color: ink(0x0D), inset: false })
        .box_shadow(Shadow { x: 0.0, y: 4.0, blur: 16.0, spread: -4.0, color: ink(0x14), inset: false })
}

fn section_header(title: &'static str, trailing: Option<El>, p: Palette) -> El {
    let mut r = row()
        .w_full()
        .h(32.0)
        .pb(4.0)
        .pl(8.0)
        .pr(2.0)
        .gap(4.0)
        .items_end()
        .child(text(title).grow(1.0).font(ty::LABEL_SEMI).color(p.muted));
    if let Some(btn) = trailing {
        r = r.child(btn);
    }
    r
}

#[allow(clippy::too_many_arguments)]
fn nav_row(
    key: impl Into<String>,
    ic: &'static Icon,
    label: &str,
    count: usize,
    count_color: Option<Color>,
    selected: bool,
    p: Palette,
    on_press: impl Fn(&mut HaulState) + 'static,
) -> El {
    let count_str = group_digits(count);
    let r = row()
        .key(key)
        .role("button")
        .label(label.to_owned())
        .a11y_value(count_str.clone())
        .checked(selected)
        .focusable(true)
        .keyboard_focus_only()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(28.0)
        .px(8.0)
        .gap(8.0)
        .radius(6.0)
        .continuous_corners()
        .center_y()
        .on_press(on_press)
        .child(row().w(14.0).center().child(icons::glyph(ic, 12.0, p.accent)))
        .child(text(label.to_owned()).grow(1.0).min_w(0.0).truncate().font(ty::BODY).color(p.ink).a11y_hidden())
        .child(text(count_str).font(ty::META_NUM).color(count_color.unwrap_or(p.muted)).a11y_hidden());
    if selected { r.fill(p.selected) } else { r.hover(p.hover) }
}

/// Live speed and the pause-all control while anything is downloading, then free disk space.
fn footer(s: &HaulState, p: Palette) -> El {
    let disk = text(format!("{} free on {}", format_bytes(s.disk.free_bytes), s.disk.volume_name))
        .w_full()
        .truncate()
        .font(ty::META)
        .color(p.muted);
    let mut block = col().key("sidebar/footer").w_full().pl(14.0).pr(8.0).pt(8.0).pb(12.0).gap(2.0);

    let active = s.count_downloading();
    if active > 0 || s.paused_all {
        let (speed, detail) = if s.paused_all {
            ("Paused".to_owned(), String::new())
        } else {
            let eta = s.aggregate_eta_secs().map(|e| format!("{} left", format_eta_short(e))).unwrap_or_default();
            (format_speed(s.total_speed_bps), eta)
        };
        let help = if s.paused_all { "Resume all" } else { "Pause all" };
        let toggle = icon_btn("sidebar/pause-all", if s.paused_all { &PLAY } else { &PAUSE }, 13.0, 24.0, p.muted, false, help, p, |s, _| {
            s.toggle_pause_all()
        })
        .help_keys([HelpKey::option(), HelpKey::cmd(), "P".into()]);
        block = block.child(
            row()
                .key("sidebar/speed")
                .w_full()
                .h(24.0)
                .gap(6.0)
                .center_y()
                .child(text(speed).font(ty::NUM_SEMI).color(p.ink))
                .child(text(detail).min_w(0.0).truncate().font(ty::META_NUM).color(p.muted))
                .child(spacer())
                .child(toggle),
        );
    } else {
        block = block.pt(12.0);
    }
    block.child(disk)
}

/// Formats a count with thousands separators: 1,284.
pub fn group_digits(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}