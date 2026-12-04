//! Main window: floating sidebar, downloads table, details inspector, and dialogs.

pub mod dialogs;
pub mod drawer;
pub mod menubar;
pub mod settings;
pub mod sidebar;
pub mod table;
pub mod widgets;

use rune::tok::motion;
use rune::{Cx, Edge, El, Spring, Transition, col, el, row, text};

use crate::app_state::HaulState;
use crate::theme::{Palette, ty};
use crate::ui::dialogs::modal_layers;
use crate::ui::drawer::{DRAWER_W, drawer_view};
use crate::ui::sidebar::sidebar_view;
use crate::ui::table::table_pane;

/// Width the floating sidebar takes, including its inset from the window edges.
const SIDEBAR_SPAN: f32 = 236.0;

pub fn main_view(s: &HaulState, cx: &mut Cx<HaulState>) -> El {
    let p = Palette::of(s.is_dark(cx.system_dark()));
    let selected_dl = if s.drawer_open { s.selected_download() } else { None };

    let mut pane_w = cx.window_size().0;
    if s.sidebar_open {
        pane_w -= SIDEBAR_SPAN;
    }
    if selected_dl.is_some() {
        pane_w -= DRAWER_W;
    }

    let mut shell = row().key("shell").w_full().h_full().min_h(0.0).fill(p.bg);

    if s.sidebar_open {
        shell = shell.child(
            col()
                .key("shell/sidebar-inset")
                .padding(8.0)
                .h_full()
                .transition(slide_from(Edge::Leading))
                .paint_order(1)
                .child(sidebar_view(s, p)),
        );
    }

    shell = shell.child(table_pane(s, pane_w, p));

    if let Some(dl) = selected_dl {
        shell = shell.child(drawer_view(s, dl, p).transition(slide_from(Edge::Trailing)).paint_order(1));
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