//! Main window: floating sidebar, downloads table, details inspector, and dialogs.

pub mod dialogs;
pub mod drawer;
pub mod menubar;
pub mod settings;
pub mod sidebar;
pub mod table;
pub mod widgets;

use rune::tok::motion;
use rune::{Cursor, Cx, Drag, Edge, El, Phase as DragPhase, Spring, Transition, el, row, text};

use crate::app_state::HaulState;
use crate::theme::{Palette, ty};
use crate::ui::dialogs::modal_layers;
use crate::ui::drawer::drawer_view;
use crate::ui::sidebar::sidebar_view;
use crate::ui::table::table_pane;

/// A panel width the user can drag between `min` and `max`.
pub struct PanelWidth {
    pub min: f32,
    pub default: f32,
    pub max: f32,
}

pub const SIDEBAR_W: PanelWidth = PanelWidth { min: 180.0, default: 220.0, max: 320.0 };
pub const DRAWER_W: PanelWidth = PanelWidth { min: 280.0, default: 320.0, max: 520.0 };

/// Gap between the floating sidebar and the window edges.
pub const SIDEBAR_INSET: f32 = 8.0;
/// The corner radius macOS gives this window. Nested corners subtract their inset from it.
pub const WINDOW_RADIUS: f32 = 16.0;
/// The narrowest the downloads table gets before the panels beside it give up width.
const TABLE_MIN_W: f32 = 360.0;

pub fn main_view(s: &HaulState, cx: &mut Cx<HaulState>) -> El {
    let p = Palette::of(s.is_dark(cx.system_dark()));
    let selected_dl = if s.drawer_open { s.selected_download() } else { None };

    let window_w = cx.window_size().0;
    let sidebar_w = if s.sidebar_open {
        s.sidebar_w.min(window_w - TABLE_MIN_W - 2.0 * SIDEBAR_INSET).max(SIDEBAR_W.min)
    } else {
        0.0
    };
    let sidebar_span = if s.sidebar_open { sidebar_w + 2.0 * SIDEBAR_INSET } else { 0.0 };
    let drawer_w = if selected_dl.is_some() {
        s.drawer_w.min(window_w - sidebar_span - TABLE_MIN_W).max(DRAWER_W.min)
    } else {
        0.0
    };
    let pane_w = window_w - sidebar_span - drawer_w;

    let mut shell = row().key("shell").w_full().h_full().min_h(0.0).fill(p.bg);

    if s.sidebar_open {
        shell = shell.child(
            row()
                .key("shell/sidebar-inset")
                .pl(SIDEBAR_INSET)
                .py(SIDEBAR_INSET)
                .h_full()
                .transition(slide_from(Edge::Leading))
                .paint_order(1)
                .child(sidebar_view(s, sidebar_w, p))
                .child(resize_handle("shell/sidebar-resize", SIDEBAR_INSET, "Resize sidebar", |s, d| {
                    resize(&mut s.sidebar_w, d, 1.0, &SIDEBAR_W)
                })),
        );
    }

    shell = shell.child(table_pane(s, pane_w, p));

    if let Some(dl) = selected_dl {
        let handle = resize_handle("drawer/resize", 6.0, "Resize details", |s, d| resize(&mut s.drawer_w, d, -1.0, &DRAWER_W))
            .pin(Some(-3.0), Some(0.0), None, Some(0.0));
        shell = shell.child(
            drawer_view(s, dl, drawer_w, p).child(handle).transition(slide_from(Edge::Trailing)).paint_order(1),
        );
    }

    let mut root = el()
        .key("window/root")
        .w_full()
        .h_full()
        .fill(p.bg)
        .motion(Spring::NONE)
        .accepts_extensions(&["torrent"])
        .on_drop_hover(|s: &mut HaulState, over, tx| {
            tx.animated();
            s.drop_hover = over;
        })
        .on_drop_files(|s: &mut HaulState, paths, tx| {
            s.drop_hover = false;
            s.import_dropped_files(paths, tx);
        })
        .child(shell);

    if s.drop_hover {
        root = root.child(
            el().key("drop-overlay")
                .pin(Some(12.0), Some(12.0), Some(12.0), Some(12.0))
                .radius(16.0)
                .continuous_corners()
                .fill(p.accent_soft)
                .border(1.5, p.accent)
                .center()
                .transition_motion(motion::CSS_ENTER, motion::CSS_EXIT)
                .child(text("Drop a .torrent file to add it").font(ty::TITLE).color(p.accent)),
        );
    }

    if let Some((scrim, layer)) = modal_layers(s, p) {
        root = root.child(scrim).child(layer);
    }

    root
}

/// A side panel's entrance and exit: it slides in from its own edge, opaque until it is almost
/// gone, on the same spring as the table beside it.
fn slide_from(edge: Edge) -> Transition {
    Transition::move_edge(edge).fade_last(0.01).springs(motion::pair::GLIDE)
}

/// An invisible strip that resizes the panel beside it, with the column-resize pointer.
fn resize_handle(key: &'static str, width: f32, label: &'static str, on_drag: fn(&mut HaulState, &mut Drag)) -> El {
    el().key(key)
        .w(width)
        .h_full()
        .label(label)
        .cursor(Cursor::ResizeColumn)
        .no_window_drag()
        .on_drag(move |s: &mut HaulState, d: &mut Drag, _| on_drag(s, d))
}

/// Applies one drag phase to a panel width. `direction` is 1.0 when dragging right widens the
/// panel and -1.0 when dragging left does. Escape puts the starting width back.
fn resize(width: &mut f32, d: &mut Drag, direction: f32, limits: &PanelWidth) {
    match d.phase {
        DragPhase::Down => d.data = *width,
        DragPhase::Move => *width = (d.data + direction * d.dx).clamp(limits.min, limits.max),
        DragPhase::Up if d.cancelled() => *width = d.data,
        DragPhase::Up => {}
    }
}
