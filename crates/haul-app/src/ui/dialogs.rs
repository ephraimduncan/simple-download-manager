//! Sheets shown over a window: Add download, Add torrent, Refresh link, New site rule,
//! New queue, and the confirmation before removing a partly downloaded file.

use haul_core::CategoryId;
use haul_core::format::format_bytes;
use haul_core::state::download::DownloadState;
use haul_core::state::modal::{
    AddDownloadDialog, AddQueueDialog, AddTorrentDialog, ConfirmRemoveDialog, ModalState,
    ProbeStatus, RefreshLinkDialog, StartTiming,
};
use rune::{
    Align, Curve, Easing, El, InputMode, PopupItem, PopupMenu, ScrollSpec, TextEdit, Transition, Vec2, col, el, row,
    spacer, text, text_input,
};

use crate::app_state::HaulState;
use crate::icons::{self, ALERT_CIRCLE, FOLDER, LINK};
use crate::theme::{Palette, apply_dialog_elevation, ty};
use crate::ui::drawer::{failure_copy, seed_policy_from_id, seed_policy_menu};
use crate::ui::widgets::{
    Tick, check_row, destructive_btn, modal_field_row, primary_btn, secondary_btn, segmented_control, select_chip,
    toggle_switch,
};

const WIDE: f32 = 540.0;
const NARROW: f32 = 460.0;
const EASE_OUT: Easing = Easing::cubic(0.23, 1.0, 0.32, 1.0);

/// The scrim and the sheet above it, as two siblings so each can enter and leave on its own:
/// the scrim fades while the sheet scales in from just under the toolbar.
pub fn modal_layers(s: &HaulState, p: Palette) -> Option<(El, El)> {
    let sheet = match &s.modal {
        ModalState::Closed => return None,
        ModalState::AddDownload(dlg) => add_download_sheet(s, dlg, p),
        ModalState::AddTorrent(dlg) => add_torrent_sheet(dlg, p),
        ModalState::RefreshLink(dlg) => refresh_link_sheet(s, dlg, p),
        ModalState::AddSiteRule(_) => add_site_rule_sheet(s, p),
        ModalState::AddQueue(dlg) => add_queue_sheet(s, dlg, p),
        ModalState::ConfirmRemove(dlg) => confirm_remove_sheet(dlg, p),
    };
    let enter = Curve::tween(0.2, EASE_OUT);
    let exit = Curve::tween(0.15, EASE_OUT);
    let scrim = el()
        .key("modal/scrim")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(p.scrim)
        .transition(Transition::opacity())
        .transition_motion(enter, exit);
    let layer = col()
        .key("modal/layer")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .items_center()
        .pt(60.0)
        .transition(Transition::asymmetric(Transition::scale_anchor(0.97, Vec2::new(0.5, 0.0)), Transition::opacity()))
        .transition_motion(enter, exit)
        .child(sheet);
    Some((scrim, layer))
}

fn sheet(key: &'static str, label: &'static str, width: f32, p: Palette) -> El {
    apply_dialog_elevation(
        col()
            .key(key)
            .role("dialog")
            .label(label)
            .modal(true, |s: &mut HaulState| s.close_modal())
            .on_escape(|s: &mut HaulState, _| s.close_modal())
            .w(width)
            .radius(16.0)
            .continuous_corners()
            .clip_rounded(16.0),
        p,
    )
}

fn title(t: impl Into<String>, p: Palette) -> El {
    text(t.into()).w_full().max_lines(2).font(ty::TITLE).color(p.ink)
}

fn footer(leading: Option<El>, buttons: Vec<El>) -> El {
    let mut f = row().w_full().px(20.0).pt(16.0).pb(20.0).gap(8.0).center_y();
    if let Some(l) = leading {
        f = f.child(l);
    }
    f = f.child(spacer());
    for b in buttons {
        f = f.child(b);
    }
    f
}

/// A text field box: an optional leading icon and the input, with a focus ring.
fn field_box(icon: Option<&'static rune::Icon>, input: El, invalid: bool, p: Palette) -> El {
    let mut b = row()
        .w_full()
        .h(32.0)
        .px(10.0)
        .gap(8.0)
        .radius(8.0)
        .continuous_corners()
        .fill(p.side)
        .border(0.5, if invalid { p.danger } else { p.line })
        .focus_within_ring(3.0, 0.0, p.accent.alpha(0.4))
        .center_y();
    if let Some(ic) = icon {
        b = b.child(icons::glyph(ic, 12.0, p.faint));
    }
    b.child(input)
}

fn input(edit: &TextEdit, key: &'static str, label: &'static str, placeholder: &'static str, p: Palette) -> El {
    text_input(edit, ty::BODY)
        .key(key)
        .label(label)
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .h(20.0)
        .align_y(Align::Center)
        .color(p.ink)
        .placeholder(placeholder, p.faint)
        .caret(p.accent, p.accent_soft)
}

fn error_line(key: &'static str, msg: &str, p: Palette) -> El {
    row()
        .key(key)
        .w_full()
        .gap(6.0)
        .items_start()
        .child(row().h(16.0).center_y().child(icons::glyph(&ALERT_CIRCLE, 12.0, p.danger)))
        .child(text(msg.to_owned()).grow(1.0).min_w(0.0).wrap().max_lines(2).font(ty::META).color(p.danger))
}

fn category_menu(current: CategoryId) -> PopupMenu {
    CategoryId::BUILTIN
        .into_iter()
        .fold(PopupMenu::new(), |menu, c| menu.item(PopupItem::new(c.label(), c.label()).checked(c == current)))
}

fn picked_category(picked: Option<&str>) -> Option<CategoryId> {
    picked.and_then(|label| CategoryId::BUILTIN.into_iter().find(|c| c.label() == label))
}

fn add_download_sheet(s: &HaulState, dlg: &AddDownloadDialog, p: Palette) -> El {
    let error = match &dlg.probe {
        ProbeStatus::Error(msg) => Some(msg.as_str()),
        _ => None,
    };
    let url = field_box(
        Some(&LINK),
        input(&s.url_edit, "add-url-input", "Download link", "https://… or magnet:?xt=…", p)
            .input_mode(InputMode::Url)
            .invalid(error.is_some())
            .on_edit(|s: &mut HaulState| &mut s.url_edit)
            .on_input_change(|s: &mut HaulState, _| s.on_url_input_changed())
            .on_submit(|s: &mut HaulState, tx| s.submit_add_download(tx)),
        error.is_some(),
        p,
    );

    // A fixed-height line under the field, so the field doesn't move as the link is checked.
    let status = match &dlg.probe {
        ProbeStatus::Ready { filename, size_bytes, supports_ranges } => {
            let meta = match (size_bytes, supports_ranges) {
                (Some(sz), true) => format_bytes(*sz),
                (Some(sz), false) => format!("{} · can't resume", format_bytes(*sz)),
                (None, true) => String::new(),
                (None, false) => "Can't resume".into(),
            };
            row()
                .w_full()
                .min_h(18.0)
                .px(10.0)
                .gap(8.0)
                .center_y()
                .child(icons::glyph(icons::category_icon(dlg.category), 12.0, p.faint))
                .child(text(filename.clone()).grow(1.0).min_w(0.0).truncate_middle().font(ty::BODY_MED).color(p.ink))
                .child(text(meta).font(ty::META_NUM).color(p.muted))
        }
        ProbeStatus::Probing { .. } => row()
            .w_full()
            .min_h(18.0)
            .px(10.0)
            .center_y()
            .child(text("Checking link…").font(ty::META).color(p.muted)),
        ProbeStatus::Error(msg) => error_line("add-url-error", msg, p),
        ProbeStatus::Idle => row().w_full().min_h(18.0),
    };

    let current_cat = dlg.category;
    let category = modal_field_row(
        "Category",
        row()
            .w_full()
            .gap(10.0)
            .center_y()
            .child(select_chip("add/cat", Some(icons::category_icon(current_cat)), current_cat.label(), p, move |_, tx| {
                tx.popup_menu(category_menu(current_cat), "add/cat", |s: &mut HaulState, picked, _| {
                    if let Some(cat) = picked_category(picked) {
                        let folder = s.settings.category_folder(cat).to_owned();
                        if let ModalState::AddDownload(ref mut d) = s.modal {
                            d.category = cat;
                            d.folder = folder;
                        }
                    }
                });
            }))
            .child(text(dlg.folder.clone()).grow(1.0).min_w(0.0).truncate_middle().font(ty::BODY).color(p.muted)),
        p,
    );

    let tonight = s
        .settings
        .queues
        .iter()
        .find(|q| q.overnight_icon)
        .and_then(|q| q.start_time)
        .map_or_else(|| "Tonight".to_owned(), |t| format!("Tonight at {}", t.format_short()));
    let start_item = |key: &'static str, label: String, timing: StartTiming| -> crate::ui::widgets::SegmentItem {
        (
            key,
            label,
            dlg.start == timing,
            Box::new(move |s: &mut HaulState, _| {
                if let ModalState::AddDownload(ref mut d) = s.modal {
                    d.start = timing;
                }
            }),
        )
    };
    let start = modal_field_row(
        "Start",
        segmented_control(
            "add/start",
            p,
            vec![
                start_item("add/start-now", "Now".into(), StartTiming::Now),
                start_item("add/start-tonight", tonight, StartTiming::Tonight),
                start_item("add/start-paused", "Paused".into(), StartTiming::Paused),
            ],
        ),
        p,
    );

    let conns = dlg.connections;
    let connections = modal_field_row(
        "Connections",
        select_chip("add/conns", None, conns.to_string(), p, move |_, tx| {
            let menu = [16u8, 8, 4, 2, 1]
                .into_iter()
                .fold(PopupMenu::new(), |m, n| m.item(PopupItem::new(n.to_string(), n.to_string()).checked(n == conns)));
            tx.popup_menu(menu, "add/conns", |s: &mut HaulState, picked, _| {
                if let Some(v) = picked.and_then(|v| v.parse::<u8>().ok())
                    && let ModalState::AddDownload(ref mut d) = s.modal
                {
                    d.connections = v;
                }
            });
        }),
        p,
    );

    let hint = dlg.from_clipboard.then(|| text("Pasted from your clipboard").font(ty::META).color(p.muted));
    let primary_label = if error.is_some() && !matches!(dlg.probe, ProbeStatus::Idle) && !s.url_edit.text.trim().is_empty() {
        "Download Anyway"
    } else {
        "Download"
    };
    sheet("modal/add-download", "Add download", WIDE, p)
        .child(col().w_full().px(20.0).pt(20.0).gap(14.0).child(title("Add download", p)).child(url).child(status))
        .child(el().h(10.0))
        .child(category)
        .child(start)
        .child(connections)
        .child(footer(
            hint,
            vec![
                secondary_btn("add/cancel", None, "Cancel", p, |s, _| s.close_modal()),
                primary_btn("add/download", primary_label, p, true, |s, tx| s.submit_add_download(tx)),
            ],
        ))
}

fn add_torrent_sheet(dlg: &AddTorrentDialog, p: Palette) -> El {
    let subtitle = if dlg.peers_found > 0 {
        format!("{} · {} peers found", dlg.source_label, dlg.peers_found)
    } else {
        dlg.source_label.clone()
    };

    let selected = dlg.files.iter().filter(|f| f.selected).count();
    let total = dlg.files.len();
    let selected_bytes: u64 = dlg.files.iter().filter(|f| f.selected).map(|f| f.size_bytes).sum();
    let all_bytes: u64 = dlg.files.iter().map(|f| f.size_bytes).sum();

    let mut tree = col()
        .w_full()
        .min_h(64.0)
        .py(4.0)
        .px(10.0)
        .radius(10.0)
        .continuous_corners()
        .fill(p.side)
        .border(0.5, p.line);

    if let Some(err) = &dlg.error {
        tree = tree.py(12.0).child(error_line("add-t/error", &format!("Couldn't read this torrent: {err}"), p));
    } else if dlg.files.is_empty() {
        let msg = if dlg.loading_attempt.is_some() { "Getting the file list from peers…" } else { "No files in this torrent" };
        tree = tree.center().child(text(msg).font(ty::META).color(p.muted));
    } else {
        if let Some(root) = &dlg.root_folder {
            let tick = match selected {
                0 => Tick::Off,
                n if n == total => Tick::On,
                _ => Tick::Mixed,
            };
            tree = tree.child(
                check_row("add-t/root", tick, root, p, |s, _| {
                    if let ModalState::AddTorrent(ref mut d) = s.modal {
                        let select_all = d.files.iter().any(|f| !f.selected);
                        for f in &mut d.files {
                            f.selected = select_all;
                        }
                    }
                })
                .child(icons::glyph(&FOLDER, 12.0, p.faint))
                .child(text(root.clone()).grow(1.0).min_w(0.0).truncate_middle().font(ty::BODY_MED).color(p.ink))
                .child(text(format_bytes(all_bytes)).font(ty::META_NUM).color(p.muted)),
            );
        }
        let indent = if dlg.root_folder.is_some() { 22.0 } else { 0.0 };
        let mut files = col().key("add-t/files").w_full().max_h(224.0).scroll(ScrollSpec::default());
        for f in &dlg.files {
            let index = f.index;
            let ic = if f.is_dir_summary {
                &FOLDER
            } else {
                let cat = haul_core::rules::classify_by_extension(&f.path, &haul_core::Settings::default())
                    .unwrap_or(CategoryId::Documents);
                icons::category_icon(cat)
            };
            files = files.child(
                check_row(format!("add-t/file/{index}"), f.selected.into(), &f.path, p, move |s, _| {
                    if let ModalState::AddTorrent(ref mut d) = s.modal
                        && let Some(item) = d.files.iter_mut().find(|x| x.index == index)
                    {
                        item.selected = !item.selected;
                    }
                })
                .pl(indent)
                .child(icons::glyph(ic, 12.0, p.faint))
                .child(
                    text(f.path.clone())
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate_middle()
                        .help_when_truncated(f.path.clone())
                        .font(if f.is_dir_summary { ty::BODY_MED } else { ty::BODY })
                        .color(if f.selected { p.ink } else { p.muted }),
                )
                .child(text(format_bytes(f.size_bytes)).font(ty::META_NUM).color(p.muted)),
            );
        }
        tree = tree.child(files);
    }

    let files_section = col()
        .w_full()
        .px(20.0)
        .pt(16.0)
        .gap(8.0)
        .child(
            row()
                .w_full()
                .items_end()
                .child(text("Files").grow(1.0).font(ty::META_SEMI).color(p.muted))
                .child(text(format!("{selected} of {total} · {}", format_bytes(selected_bytes))).font(ty::META_NUM).color(p.muted)),
        )
        .child(tree);

    let play_row = modal_field_row(
        "Play early",
        row()
            .w_full()
            .gap(10.0)
            .center_y()
            .child(toggle_switch("add-t/play-early", dlg.play_early, "Play early", p, |s, _| {
                if let ModalState::AddTorrent(ref mut d) = s.modal {
                    d.play_early = !d.play_early;
                }
            }))
            .child(text("Download in order so videos can play sooner").min_w(0.0).truncate().font(ty::BODY).color(p.muted)),
        p,
    );

    let policy = dlg.seed_policy;
    let seed_row = modal_field_row(
        "Stop seeding",
        select_chip("add-t/seed", None, policy.label(), p, move |_, tx| {
            tx.popup_menu(seed_policy_menu(policy), "add-t/seed", |s: &mut HaulState, picked, _| {
                if let Some(next) = picked.and_then(seed_policy_from_id)
                    && let ModalState::AddTorrent(ref mut d) = s.modal
                {
                    d.seed_policy = next;
                }
            });
        }),
        p,
    );

    let current_cat = dlg.category;
    let category_row = modal_field_row(
        "Category",
        row()
            .w_full()
            .gap(10.0)
            .center_y()
            .child(select_chip("add-t/cat", Some(icons::category_icon(current_cat)), current_cat.label(), p, move |_, tx| {
                tx.popup_menu(category_menu(current_cat), "add-t/cat", |s: &mut HaulState, picked, _| {
                    if let Some(cat) = picked_category(picked) {
                        let folder = s.settings.category_folder(cat).to_owned();
                        if let ModalState::AddTorrent(ref mut d) = s.modal {
                            d.category = cat;
                            d.folder = folder;
                        }
                    }
                });
            }))
            .child(text(dlg.folder.clone()).grow(1.0).min_w(0.0).truncate_middle().font(ty::BODY).color(p.muted)),
        p,
    );

    sheet("modal/add-torrent", "Add torrent", WIDE, p)
        .child(
            col()
                .w_full()
                .px(20.0)
                .pt(20.0)
                .gap(2.0)
                .child(title(dlg.name.clone(), p))
                .child(text(subtitle).w_full().truncate().font(ty::META).color(p.muted)),
        )
        .child(files_section)
        .child(el().h(10.0))
        .child(play_row)
        .child(seed_row)
        .child(category_row)
        .child(footer(
            None,
            vec![
                secondary_btn("add-t/cancel", None, "Cancel", p, |s, _| s.close_modal()),
                primary_btn("add-t/download", "Download", p, true, |s, _| s.submit_add_torrent()),
            ],
        ))
}

fn refresh_link_sheet(s: &HaulState, dlg: &RefreshLinkDialog, p: Palette) -> El {
    let explanation = match s.downloads.iter().find(|d| d.id == dlg.download_id).map(|d| &d.state) {
        Some(DownloadState::Failed { reason, expired_link: false, .. }) => failure_copy(reason, false),
        _ => "The old link expired. Copy a fresh link to this file from the website.".into(),
    };
    let kept = match dlg.total_bytes {
        Some(total) => format!("Continues from {} of {}", format_bytes(dlg.already_downloaded), format_bytes(total)),
        None => format!("Keeps the {} already downloaded", format_bytes(dlg.already_downloaded)),
    };
    let url = field_box(
        Some(&LINK),
        input(&s.refresh_url_edit, "refresh-url-input", "New download link", "https://", p)
            .input_mode(InputMode::Url)
            .on_edit(|s: &mut HaulState| &mut s.refresh_url_edit)
            .on_submit(|s: &mut HaulState, _| s.submit_refresh_link()),
        false,
        p,
    );

    sheet("modal/refresh-link", "Refresh link", WIDE, p)
        .child(
            col()
                .w_full()
                .px(20.0)
                .pt(20.0)
                .gap(4.0)
                .child(title(format!("Refresh link for “{}”", dlg.filename), p))
                .child(text(explanation).w_full().wrap().font(ty::BODY).color(p.muted)),
        )
        .child(col().w_full().px(20.0).pt(14.0).child(url))
        .child(footer(
            Some(text(kept).min_w(0.0).truncate().font(ty::META_NUM).color(p.muted)),
            vec![
                secondary_btn("rf/cancel", None, "Cancel", p, |s, _| s.close_modal()),
                primary_btn("rf/resume", "Resume download", p, true, |s, _| s.submit_refresh_link()),
            ],
        ))
}

fn add_site_rule_sheet(s: &HaulState, p: Palette) -> El {
    let field = |key: &'static str, label: &'static str, edit: &TextEdit, placeholder: &'static str, access: fn(&mut HaulState) -> &mut TextEdit| {
        field_box(
            None,
            input(edit, key, label, placeholder, p).on_edit(access).on_submit(|s: &mut HaulState, _| s.submit_add_site_rule()),
            false,
            p,
        )
    };
    sheet("modal/add-site-rule", "New site rule", NARROW, p)
        .child(col().w_full().px(20.0).pt(20.0).pb(10.0).child(title("New site rule", p)))
        .child(modal_field_row("Website", field("rule-host-input", "Website", &s.rule_host_edit, "example.com", |s| &mut s.rule_host_edit), p))
        .child(modal_field_row("Link contains", field("rule-path-input", "Link contains", &s.rule_path_edit, "/releases/ (optional)", |s| &mut s.rule_path_edit), p))
        .child(modal_field_row("Save to", field("rule-folder-input", "Save to", &s.rule_folder_edit, "~/Downloads/Custom", |s| &mut s.rule_folder_edit), p))
        .child(footer(
            None,
            vec![
                secondary_btn("sr/cancel", None, "Cancel", p, |s, _| s.close_modal()),
                primary_btn("sr/save", "Add rule", p, true, |s, _| s.submit_add_site_rule()),
            ],
        ))
}

fn add_queue_sheet(s: &HaulState, dlg: &AddQueueDialog, p: Palette) -> El {
    let name = field_box(
        None,
        input(&s.queue_name_edit, "queue-name-input", "Queue name", "Weekend sync", p)
            .on_edit(|s: &mut HaulState| &mut s.queue_name_edit)
            .on_submit(|s: &mut HaulState, _| s.submit_add_queue()),
        false,
        p,
    );
    let window = if dlg.scheduled {
        format!("{}:{:02}–{}:{:02}", dlg.start_hour, dlg.start_minute, dlg.stop_hour, dlg.stop_minute)
    } else {
        "Runs anytime".into()
    };
    sheet("modal/add-queue", "New queue", NARROW, p)
        .child(col().w_full().px(20.0).pt(20.0).pb(10.0).child(title("New queue", p)))
        .child(modal_field_row("Name", name, p))
        .child(modal_field_row(
            "Schedule",
            row()
                .gap(10.0)
                .center_y()
                .child(toggle_switch("q/sched", dlg.scheduled, "Schedule", p, |s, _| {
                    if let ModalState::AddQueue(ref mut d) = s.modal {
                        d.scheduled = !d.scheduled;
                    }
                }))
                .child(text(window).font(ty::NUM).color(p.muted)),
            p,
        ))
        .child(footer(
            None,
            vec![
                secondary_btn("q/cancel", None, "Cancel", p, |s, _| s.close_modal()),
                primary_btn("q/create", "Create queue", p, true, |s, _| s.submit_add_queue()),
            ],
        ))
}

fn confirm_remove_sheet(dlg: &ConfirmRemoveDialog, p: Palette) -> El {
    let body = format!(
        "{} is downloaded so far. Removing it stops the download, and it can't be resumed.",
        format_bytes(dlg.downloaded_bytes)
    );
    sheet("modal/confirm-remove", "Remove download", NARROW, p)
        .role("alertdialog")
        .child(
            col()
                .w_full()
                .px(20.0)
                .pt(20.0)
                .gap(6.0)
                .child(title(format!("Remove “{}”?", dlg.name), p))
                .child(text(body).w_full().wrap().font(ty::BODY).color(p.muted)),
        )
        .child(footer(
            None,
            vec![
                secondary_btn("rm/cancel", None, "Cancel", p, |s, _| s.close_modal()).autofocus(),
                destructive_btn("rm/confirm", "Remove", p, |s, _| s.confirm_remove()),
            ],
        ))
}