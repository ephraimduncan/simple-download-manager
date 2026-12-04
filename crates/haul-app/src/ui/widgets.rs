//! Shared controls: dividers, buttons, pop-up buttons, checkboxes, switches, segmented controls,
//! the progress bar, and form rows.

use haul_core::model::{Download, Segment};
use rune::tok::motion;
use rune::{Color, Cursor, El, Icon, Shadow, Shape, Transition, canvas_with, col, el, row, text};

use crate::app_state::HaulState;
use crate::icons::{self, CHECK, CHEVRON_UPDOWN, DASH};
use crate::theme::{Palette, apply_control_elevation, apply_primary_elevation, ty};

/// A 0.5 pt divider that spans the full width of the surface it splits.
pub fn divider(p: Palette) -> El {
    el().w_full().h(0.5).fill(p.line)
}

/// A borderless toolbar-style button. `help` is both its tooltip and its accessible name.
#[allow(clippy::too_many_arguments)]
pub fn icon_btn(
    key: impl Into<String>,
    ic: &'static Icon,
    ic_size: f32,
    box_size: f32,
    color: Color,
    active: bool,
    help: impl Into<String>,
    p: Palette,
    on_press: impl Fn(&mut HaulState, &mut rune::Tx) + 'static,
) -> El {
    let help = help.into();
    let b = row()
        .key(key)
        .role("button")
        .label(help.clone())
        .help(help)
        .focusable(true)
        .keyboard_focus_only()
        .cursor(Cursor::Pointer)
        .size(box_size, box_size)
        .radius(6.0)
        .continuous_corners()
        .center()
        .hover(p.hover)
        .press(p.selected)
        .on_press_tx(on_press)
        .child(icons::glyph(ic, ic_size, color));
    if active { b.fill(p.selected) } else { b }
}

pub fn primary_btn(
    key: impl Into<String>,
    label: impl Into<String>,
    p: Palette,
    is_default: bool,
    on_press: impl Fn(&mut HaulState, &mut rune::Tx) + 'static,
) -> El {
    let label = label.into();
    let b = apply_primary_elevation(
        push_button(key, &label)
            .press_brightness(0.9)
            .on_press_tx(on_press)
            .child(text(label).font(ty::BODY_MED).color(p.on_accent).a11y_hidden()),
        p,
    );
    if is_default { b.default_button() } else { b }
}

pub fn secondary_btn(
    key: impl Into<String>,
    leading: Option<&'static Icon>,
    label: impl Into<String>,
    p: Palette,
    on_press: impl Fn(&mut HaulState, &mut rune::Tx) + 'static,
) -> El {
    bordered_btn(key, leading, label.into(), p.ink, p, on_press)
}

/// A bordered button whose action can't be undone, such as Remove.
pub fn destructive_btn(
    key: impl Into<String>,
    label: impl Into<String>,
    p: Palette,
    on_press: impl Fn(&mut HaulState, &mut rune::Tx) + 'static,
) -> El {
    bordered_btn(key, None, label.into(), p.danger, p, on_press)
}

fn bordered_btn(
    key: impl Into<String>,
    leading: Option<&'static Icon>,
    label: String,
    color: Color,
    p: Palette,
    on_press: impl Fn(&mut HaulState, &mut rune::Tx) + 'static,
) -> El {
    let mut b = push_button(key, &label)
        .pl(if leading.is_some() { 10.0 } else { 12.0 })
        .press(p.selected)
        .on_press_tx(on_press);
    if let Some(ic) = leading {
        b = b.child(icons::glyph(ic, 12.0, color));
    }
    apply_control_elevation(b.child(text(label).font(ty::BODY_MED).color(color).a11y_hidden()), p)
}

fn push_button(key: impl Into<String>, label: &str) -> El {
    row()
        .key(key)
        .role("button")
        .label(label.to_owned())
        .focusable(true)
        .keyboard_focus_only()
        .cursor(Cursor::Pointer)
        .h(28.0)
        .px(12.0)
        .gap(6.0)
        .radius(6.0)
        .continuous_corners()
        .center()
}

/// A pop-up button: the current choice with up and down chevrons, opening a menu on press.
pub fn select_chip(
    key: impl Into<String>,
    leading: Option<&'static Icon>,
    label: impl Into<String>,
    p: Palette,
    on_press: impl Fn(&mut HaulState, &mut rune::Tx) + 'static,
) -> El {
    let label = label.into();
    let mut b = row()
        .key(key)
        .role("button")
        .label(label.clone())
        .focusable(true)
        .keyboard_focus_only()
        .cursor(Cursor::Pointer)
        .h(26.0)
        .min_w(0.0)
        .pl(8.0)
        .pr(5.0)
        .gap(6.0)
        .radius(6.0)
        .continuous_corners()
        .center_y()
        .press(p.selected)
        .on_press_tx(on_press);
    if let Some(ic) = leading {
        b = b.child(icons::glyph(ic, 12.0, p.faint));
    }
    b = b
        .child(text(label).min_w(0.0).truncate_middle().font(ty::BODY).color(p.ink).a11y_hidden())
        .child(icons::glyph(&CHEVRON_UPDOWN, 12.0, p.faint));
    apply_control_elevation(b, p)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tick {
    Off,
    On,
    Mixed,
}

impl From<bool> for Tick {
    fn from(on: bool) -> Self {
        if on { Tick::On } else { Tick::Off }
    }
}

/// A row that toggles a checkbox when pressed anywhere along it. Callers add the label content.
pub fn check_row(
    key: impl Into<String>,
    tick: Tick,
    label: &str,
    p: Palette,
    on_press: impl Fn(&mut HaulState, &mut rune::Tx) + 'static,
) -> El {
    let r = row()
        .key(key)
        .role("checkbox")
        .label(label.to_owned())
        .focusable(true)
        .keyboard_focus_only()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(28.0)
        .gap(8.0)
        .center_y()
        .on_press_tx(on_press)
        .child(check_box(tick, p));
    if tick == Tick::Mixed { r.checked_mixed() } else { r.checked(tick == Tick::On) }
}

fn check_box(tick: Tick, p: Palette) -> El {
    let b = row().size(14.0, 14.0).radius(4.0).center();
    let mark = match tick {
        Tick::Off => return b.fill(p.control_bg).border(1.0, p.check_ring),
        Tick::On => &CHECK,
        Tick::Mixed => &DASH,
    };
    b.fill(p.accent_fill)
        .child(icons::glyph(mark, 10.0, p.on_accent).transition(Transition::none()))
}

pub fn toggle_switch(
    key: impl Into<String>,
    on: bool,
    label: &str,
    p: Palette,
    on_press: impl Fn(&mut HaulState, &mut rune::Tx) + 'static,
) -> El {
    let k = key.into();
    let knob = el()
        .key(format!("{k}/knob"))
        .size(14.0, 14.0)
        .radius(7.0)
        .fill(Color::WHITE)
        .box_shadow(Shadow {
            x: 0.0,
            y: 1.0,
            blur: 2.0,
            spread: 0.0,
            color: Color { r: 0.0, g: 0.0, b: 0.0, a: 0.2 },
            inset: false,
        })
        .absolute(if on { 14.0 } else { 2.0 }, 2.0);
    let track = el()
        .key(k)
        .role("switch")
        .label(label.to_owned())
        .checked(on)
        .focusable(true)
        .keyboard_focus_only()
        .cursor(Cursor::Pointer)
        .size(30.0, 18.0)
        .radius(9.0)
        .animated_changes()
        .motion(motion::SNAP)
        .on_press_tx(on_press)
        .child(knob);
    if on { track.fill(p.accent_fill) } else { track.fill(p.switch_off) }
}

pub type SegmentItem = (&'static str, String, bool, Box<dyn Fn(&mut HaulState, &mut rune::Tx)>);

pub fn segmented_control(key: impl Into<String>, p: Palette, items: Vec<SegmentItem>) -> El {
    let mut bar = row()
        .key(key)
        .h(28.0)
        .padding(2.0)
        .gap(2.0)
        .radius(8.0)
        .continuous_corners()
        .fill(p.track)
        .center_y();
    for (seg_key, label, active, cb) in items {
        let seg = row()
            .key(seg_key)
            .role("radio")
            .label(label.clone())
            .checked(active)
            .focusable(true)
            .keyboard_focus_only()
            .cursor(Cursor::Pointer)
            .h(24.0)
            .px(10.0)
            .radius(6.0)
            .continuous_corners()
            .center()
            .on_press_tx(move |s, tx| cb(s, tx))
            .child(text(label).font(ty::META_MED).color(if active { p.ink } else { p.muted }).a11y_hidden());
        bar = bar.child(if active { apply_control_elevation(seg, p) } else { seg });
    }
    bar
}

/// What a progress bar shows: one fraction, per-connection byte ranges, or torrent pieces.
pub enum Fill {
    Fraction(f32),
    Segments(Vec<Segment>),
    Pieces(Vec<u8>),
}

/// The fill that best shows how far a download has got.
pub fn download_fill(dl: &Download) -> Fill {
    if !dl.segments.is_empty() {
        Fill::Segments(dl.segments.clone())
    } else if let Some(t) = &dl.torrent {
        Fill::Pieces(t.piece_buckets.clone())
    } else {
        Fill::Fraction(dl.progress_fraction())
    }
}

/// Haul's progress bar. A multi-connection download fills from each connection's own start
/// point inside one track; a torrent shades each piece bucket by how much of it has arrived.
/// The caller sets the width.
pub fn haul_bar(fill: Fill, color: Color, height: f32, p: Palette) -> El {
    let track = p.track;
    canvas_with(move |[w, h], _| {
        let r = h / 2.0;
        let mut shape = Shape::new().rounded_rect([0.0, 0.0, w, h], r, track);
        let snap = |x: f32| (x * 2.0).round() / 2.0;
        match &fill {
            Fill::Fraction(f) => {
                let fw = snap(w * f.clamp(0.0, 1.0));
                if fw > 0.5 {
                    shape = shape.rounded_rect([0.0, 0.0, fw.max(h), h], r, color);
                }
            }
            Fill::Segments(segments) => {
                let total = segments.iter().map(|s| s.end).max().unwrap_or(0).max(1) as f32;
                for seg in segments {
                    let x0 = snap(w * seg.start as f32 / total);
                    let x1 = snap(w * seg.current.min(seg.end) as f32 / total);
                    if x1 - x0 > 0.0 {
                        shape = shape.rounded_rect([x0, 0.0, x1 - x0, h], 0.0, color);
                    }
                }
            }
            Fill::Pieces(buckets) => {
                let n = buckets.len().max(1) as f32;
                for (i, &pct) in buckets.iter().enumerate() {
                    if pct == 0 {
                        continue;
                    }
                    let x0 = snap(w * i as f32 / n);
                    let x1 = snap(w * (i + 1) as f32 / n);
                    let c = color.alpha(color.a * (0.25 + 0.75 * f32::from(pct.min(100)) / 100.0));
                    shape = shape.rounded_rect([x0, 0.0, x1 - x0, h], 0.0, c);
                }
            }
        }
        shape
    })
    .h(height)
    .clip_rounded(height / 2.0)
}

pub fn metadata_row(label: &'static str, value: El, p: Palette) -> El {
    row()
        .w_full()
        .min_h(30.0)
        .gap(12.0)
        .center_y()
        .child(text(label).w(88.0).font(ty::META).color(p.muted))
        .child(row().grow(1.0).min_w(0.0).gap(8.0).center_y().child(value))
}

pub fn modal_field_row(label: &'static str, content: El, p: Palette) -> El {
    row()
        .w_full()
        .min_h(36.0)
        .px(20.0)
        .gap(12.0)
        .center_y()
        .child(text(label).w(104.0).font(ty::BODY).color(p.muted))
        .child(row().grow(1.0).min_w(0.0).gap(8.0).center_y().child(content))
}

/// A grouped settings box: rows separated by full-width hairlines.
pub fn settings_card(key: impl Into<String>, p: Palette, rows: Vec<El>) -> El {
    let mut card = col()
        .key(key)
        .w_full()
        .radius(10.0)
        .continuous_corners()
        .clip_rounded(10.0)
        .fill(p.side)
        .border(0.5, p.line);
    for (i, r) in rows.into_iter().enumerate() {
        if i > 0 {
            card = card.child(divider(p));
        }
        card = card.child(col().w_full().px(16.0).child(r));
    }
    card
}