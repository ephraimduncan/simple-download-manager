//! Details inspector for the selected download: progress, actions, files and settings for
//! HTTP and BitTorrent downloads, and the file itself once it has finished.

use std::time::Duration;

use chrono::Utc;
use haul_core::format::{day_group_label, format_bytes, format_eta_left, format_eta_short, format_speed, format_time_hm};
use haul_core::model::{CategoryId, ChecksumStatus, DoneAction, Download, DownloadSource, SeedRatioPolicy};
use haul_core::state::download::DownloadState;
use haul_engine::EngineCommand;
use rune::tok::motion;
use rune::{Cursor, El, LiveRegion, PopupItem, PopupMenu, ScrollSpec, Transition, col, el, row, text};

use crate::app_state::HaulState;
use crate::icons::{self, CHECK, FOLDER, LINK, MORE, PAUSE, PLAY, RETRY};
use crate::theme::{Palette, ty};
use crate::ui::table::{row_menu, run_row_action};
use crate::ui::widgets::{
    Fill, check_row, destructive_btn, divider, download_fill, haul_bar, icon_btn, metadata_row, primary_btn,
    secondary_btn, select_chip, toggle_switch,
};

pub const DRAWER_W: f32 = 320.0;

pub fn drawer_view(s: &HaulState, dl: &Download, p: Palette) -> El {
    let content = if matches!(dl.state, DownloadState::Finished) {
        finished_body(s, dl, p)
    } else {
        progress_body(s, dl, p)
    };

    col()
        .key("drawer")
        .w(DRAWER_W)
        .h_full()
        .fill(p.bg)
        .border_sides([0.0, 0.0, 0.0, 0.5], p.line)
        .child(top_bar(s, dl, p))
        .child(
            col()
                .key("drawer/scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .instant_changes()
                .child(content),
        )
}

fn top_bar(s: &HaulState, dl: &Download, p: Palette) -> El {
    let id = dl.id;
    let uri = dl.source.primary_uri().to_owned();
    let copied = s.link_copied.is_some_and(|(cid, _)| cid == id);
    let copy_icon = if copied { &CHECK } else { &LINK };
    let copy_btn = row()
        .key("drawer/copy-link")
        .role("button")
        .label("Copy link")
        .help(if copied { "Copied" } else { "Copy link" })
        .focusable(true)
        .keyboard_focus_only()
        .cursor(Cursor::Pointer)
        .size(28.0, 28.0)
        .radius(6.0)
        .continuous_corners()
        .center()
        .hover(p.hover)
        .press(p.selected)
        .on_press_tx(move |s: &mut HaulState, tx| {
            tx.copy(uri.clone());
            tx.animated();
            s.link_copied = Some((id, tx.clock()));
            tx.wake_after(Duration::from_millis(1500));
            tx.announce("Link copied", LiveRegion::Polite);
        })
        .child(
            icons::glyph(copy_icon, 12.0, if copied { p.accent } else { p.muted })
                .key(format!("drawer/copy-icon/{copied}"))
                .transition(Transition::scale(0.6).allow_small_scale().springs(motion::pair::SNAP)),
        );

    let more_btn = icon_btn("drawer/more", &MORE, 14.0, 28.0, p.muted, false, "More actions", p, move |s, tx| {
        let Some(cur) = s.downloads.iter().find(|x| x.id == id) else {
            return;
        };
        let mut menu = row_menu(cur);
        if cur.is_active() && matches!(cur.source, DownloadSource::Http { .. }) {
            let limit = cur.speed_limit_bps;
            menu = menu
                .separator()
                .item(PopupItem::new("limit_off", "No Speed Limit").checked(limit.is_none()))
                .item(PopupItem::new("limit_5", "Limit to 5 MB/s").checked(limit == Some(5_000_000)))
                .item(PopupItem::new("limit_20", "Limit to 20 MB/s").checked(limit == Some(20_000_000)));
        }
        tx.popup_menu(menu, "drawer/more", move |s: &mut HaulState, picked, tx| {
            let limit = match picked {
                Some("limit_off") => None,
                Some("limit_5") => Some(5_000_000),
                Some("limit_20") => Some(20_000_000),
                _ => return run_row_action(s, id, picked, tx),
            };
            s.send_engine(EngineCommand::UpdateDownloadSpeedLimit { id, limit_bps: limit });
        });
    });

    row()
        .key("drawer/top")
        .w_full()
        .h(52.0)
        .px(12.0)
        .gap(2.0)
        .center_y()
        .justify_end()
        .window_drag()
        .child(copy_btn)
        .child(more_btn)
}

fn header(title: &str, subtitle: &str, p: Palette) -> El {
    col()
        .w_full()
        .px(20.0)
        .gap(2.0)
        .child(text(title.to_owned()).w_full().wrap_anywhere().max_lines(3).font(ty::TITLE).color(p.ink))
        .child(text(subtitle.to_owned()).w_full().truncate().font(ty::META).color(p.muted))
}

/// An unfinished download: progress, the main action, then files (torrents) and settings.
fn progress_body(s: &HaulState, dl: &Download, p: Palette) -> El {
    let id = dl.id;
    let torrent = dl.torrent.as_ref();
    let subtitle = torrent.map_or(dl.host.as_str(), |t| t.source_label.as_str());

    let (bar_color, status, status_color) = match &dl.state {
        DownloadState::Failed { stopped_pct, expired_link, .. } => {
            (p.danger, failure_label(*stopped_pct, *expired_link), p.danger)
        }
        DownloadState::Paused => (p.faint, "Paused".into(), p.muted),
        DownloadState::Queued { starts_at: Some(t) } => (p.faint, format!("Starts at {}", t.format_short()), p.muted),
        DownloadState::Queued { starts_at: None } => (p.faint, "Waiting".into(), p.muted),
        DownloadState::Cancelled => (p.faint, "Cancelled".into(), p.muted),
        _ => (p.accent, dl.eta_seconds().map(format_eta_left).unwrap_or_default(), p.muted),
    };

    let amount = match dl.total_bytes {
        Some(total) => row()
            .grow(1.0)
            .min_w(0.0)
            .gap(5.0)
            .items_end()
            .child(text(format!("{}%", dl.progress_pct())).font(ty::NUM_SEMI).color(p.ink))
            .child(text(format!("of {}", format_bytes(total))).truncate().font(ty::NUM).color(p.muted)),
        None => row().grow(1.0).child(text(format!("{} downloaded", format_bytes(dl.downloaded_bytes))).font(ty::NUM).color(p.ink)),
    };
    let fill = if dl.total_bytes.is_some() { download_fill(dl) } else { Fill::Fraction(0.0) };

    let detail = match (&dl.state, torrent) {
        (DownloadState::Failed { reason, expired_link, .. }, _) => Some(failure_copy(reason, *expired_link)),
        (DownloadState::Downloading { .. }, Some(t)) => Some(format!(
            "{} of {} peers · {} up",
            t.peers_connected,
            t.peers_total,
            format_speed(t.upload_speed_bps)
        )),
        (DownloadState::Downloading { active_conns }, None) => {
            let conns = (*active_conns).max(1);
            let noun = if conns == 1 { "connection" } else { "connections" };
            Some(format!("{conns} {noun} · {}", format_speed(dl.speed_bps)))
        }
        _ => None,
    };

    let mut progress = col()
        .w_full()
        .px(20.0)
        .gap(8.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_end()
                .child(amount)
                .child(text(status).font(ty::NUM).color(status_color)),
        )
        .child(haul_bar(fill, bar_color, 6.0, p).w_full());
    if let Some(d) = detail {
        progress = progress.child(text(d).w_full().wrap().font(ty::META_NUM).color(p.muted));
    }

    let primary = match &dl.state {
        DownloadState::Failed { expired_link: true, .. } => {
            secondary_btn("drawer/primary-action", Some(&RETRY), "Refresh link…", p, move |s, tx| s.open_refresh_link_modal(id, tx))
        }
        DownloadState::Failed { .. } => {
            secondary_btn("drawer/primary-action", Some(&RETRY), "Retry", p, move |s, tx| s.retry_download(id, tx))
        }
        DownloadState::Paused | DownloadState::Queued { .. } | DownloadState::Cancelled => {
            secondary_btn("drawer/primary-action", Some(&PLAY), "Resume", p, move |s, _| {
                s.send_engine(EngineCommand::Resume(id));
                if let Some(d) = s.downloads.iter_mut().find(|x| x.id == id) {
                    d.state = DownloadState::Downloading { active_conns: 1 };
                }
            })
        }
        _ => secondary_btn("drawer/primary-action", Some(&PAUSE), "Pause", p, move |s, _| {
            s.send_engine(EngineCommand::Pause(id));
            if let Some(d) = s.downloads.iter_mut().find(|x| x.id == id) {
                d.state = DownloadState::Paused;
                d.speed_bps = 0;
            }
        }),
    };
    let actions = row()
        .w_full()
        .px(20.0)
        .gap(8.0)
        .child(primary)
        .child(destructive_btn("drawer/remove", "Remove", p, move |s, _| s.request_remove(id)));

    let mut body = col()
        .key("drawer/body")
        .w_full()
        .pt(4.0)
        .pb(20.0)
        .child(header(&dl.name, subtitle, p))
        .child(el().h(20.0))
        .child(progress)
        .child(el().h(14.0))
        .child(actions)
        .child(el().h(20.0));

    if let Some(t) = torrent {
        body = body.child(divider(p)).child(files_section(dl, t, p));
    }
    body.child(divider(p)).child(el().h(8.0)).child(settings_section(s, dl, p))
}

fn files_section(dl: &Download, t: &haul_core::model::TorrentMeta, p: Palette) -> El {
    let id = dl.id;
    let (selected, total) = t.selected_file_count();
    let mut files = col()
        .w_full()
        .px(20.0)
        .pt(12.0)
        .pb(12.0)
        .child(
            row()
                .w_full()
                .h(24.0)
                .items_center()
                .child(text("Files").grow(1.0).font(ty::META_SEMI).color(p.muted))
                .child(text(format!("{selected} of {total}")).font(ty::META_NUM).color(p.muted)),
        );
    for f in &t.files {
        let index = f.index;
        files = files.child(
            check_row(format!("drawer/file/{id}/{index}"), f.selected.into(), &f.path, p, move |s, _| {
                if let Some(d) = s.downloads.iter_mut().find(|x| x.id == id)
                    && let Some(t) = d.torrent.as_mut()
                    && let Some(item) = t.files.iter_mut().find(|x| x.index == index)
                {
                    item.selected = !item.selected;
                }
                s.send_engine(EngineCommand::ToggleTorrentFile { id, file_index: index });
            })
            .child(
                text(f.path.clone())
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate_middle()
                    .help_when_truncated(f.path.clone())
                    .font(ty::BODY)
                    .color(if f.selected { p.ink } else { p.muted }),
            )
            .child(text(format_bytes(f.size_bytes)).font(ty::META_NUM).color(p.muted)),
        );
    }
    files
}

fn settings_section(s: &HaulState, dl: &Download, p: Palette) -> El {
    let id = dl.id;
    let mut meta = col().w_full().px(20.0);

    if let Some(t) = dl.torrent.as_ref() {
        let play_early = t.play_early;
        let policy = t.seed_policy;
        meta = meta
            .child(metadata_row(
                "Play early",
                toggle_switch("drawer/play-early", play_early, "Play early", p, move |s, _| {
                    if let Some(d) = s.downloads.iter_mut().find(|x| x.id == id)
                        && let Some(t) = d.torrent.as_mut()
                    {
                        t.play_early = !play_early;
                    }
                    s.send_engine(EngineCommand::SetTorrentPlayEarly { id, enabled: !play_early });
                }),
                p,
            ))
            .child(metadata_row("Stop seeding", seed_policy_chip(id, policy, p), p));
    } else {
        let queue_name = s.settings.queue_by_id(&dl.queue_id).map_or_else(|| "Main queue".into(), |q| q.name.clone());
        meta = meta
            .child(metadata_row("Category", category_chip(id, dl.category, p), p))
            .child(metadata_row("Queue", queue_chip(id, queue_name, p), p))
            .child(metadata_row("When done", done_action_chip(id, dl.done_action, p), p));
    }

    meta = meta.child(metadata_row("Saving to", path_text(&dl.save_dir, p), p));
    meta = meta.child(metadata_row("Added", value_text(added_label(s, dl), p), p));
    if dl.torrent.is_none() {
        let resumes = if dl.source.supports_resume() { "Resumes where it stopped" } else { "Starts over" };
        meta = meta.child(metadata_row("If interrupted", value_text(resumes.into(), p), p));
    }
    meta
}

fn finished_body(s: &HaulState, dl: &Download, p: Palette) -> El {
    let id = dl.id;
    let open_path = dl.file_path.clone();
    let reveal_path = dl.file_path.clone();

    let actions = row()
        .w_full()
        .px(20.0)
        .gap(8.0)
        .child(primary_btn("drawer/open", "Open", p, false, move |_, tx| {
            let _ = tx.open_path(&open_path);
        }))
        .child(secondary_btn("drawer/reveal", Some(&FOLDER), "Show in Finder", p, move |_, tx| {
            let _ = tx.reveal_path(&reveal_path);
        }));

    let mut meta = col().w_full().px(20.0);
    if let Some(bytes) = dl.total_bytes {
        let size = match dl.page_count {
            Some(1) => format!("{} · 1 page", format_bytes(bytes)),
            Some(n) => format!("{} · {n} pages", format_bytes(bytes)),
            None => format_bytes(bytes),
        };
        meta = meta.child(metadata_row("Size", value_text(size, p), p));
    }
    meta = meta
        .child(metadata_row("Saved to", path_text(&dl.save_dir, p), p))
        .child(metadata_row("Category", category_chip(id, dl.category, p), p))
        .child(metadata_row("Added", value_text(added_label(s, dl), p), p));
    if let Some(secs) = dl.duration_secs {
        let took = match dl.avg_speed_bps {
            Some(bps) => format!("{} at {}", format_eta_short(secs), format_speed(bps)),
            None => format_eta_short(secs),
        };
        meta = meta.child(metadata_row("Took", value_text(took, p), p));
    }
    if matches!(dl.source, DownloadSource::Http { .. }) {
        let mut checksum = row().gap(6.0).center_y().child(value_text(dl.checksum.summary(), p));
        if matches!(dl.checksum, ChecksumStatus::Unchecked) {
            checksum = checksum.child(link_btn("drawer/verify", "Verify", "Verify checksum", p, move |s| {
                s.send_engine(EngineCommand::VerifySha256 { id, expected: None });
            }));
        }
        meta = meta.child(metadata_row("Checksum", checksum, p));
    }

    col()
        .key("drawer/finished-body")
        .w_full()
        .pt(4.0)
        .pb(20.0)
        .child(header(&dl.name, &dl.host, p))
        .child(el().h(16.0))
        .child(actions)
        .child(el().h(20.0))
        .child(divider(p))
        .child(el().h(8.0))
        .child(meta)
}

fn value_text(value: String, p: Palette) -> El {
    text(value).min_w(0.0).truncate().font(ty::BODY).color(p.ink)
}

fn path_text(path: &str, p: Palette) -> El {
    text(path.to_owned()).min_w(0.0).truncate_middle().help_when_truncated(path.to_owned()).font(ty::BODY).color(p.ink)
}

fn link_btn(key: &'static str, label: &'static str, help: &'static str, p: Palette, on_press: impl Fn(&mut HaulState) + 'static) -> El {
    row()
        .key(key)
        .role("button")
        .label(help)
        .focusable(true)
        .keyboard_focus_only()
        .cursor(Cursor::Pointer)
        .h(22.0)
        .px(6.0)
        .radius(5.0)
        .center()
        .hover(p.hover)
        .on_press(on_press)
        .child(text(label).font(ty::META_MED).color(p.accent).a11y_hidden())
}

/// "Today at 12:04, from Safari", naming the source only when it's a browser or an app.
fn added_label(s: &HaulState, dl: &Download) -> String {
    let now = s.scene_now.unwrap_or_else(Utc::now);
    let when = format!("{} at {}", day_group_label(dl.added_at, now), format_time_hm(dl.added_at));
    match dl.added_from.as_str() {
        "" | "Manual" => when,
        "Clipboard" => format!("{when}, from your clipboard"),
        from => format!("{when}, from {from}"),
    }
}

/// The short status a failed download shows in the table and the inspector.
pub fn failure_label(stopped_pct: u8, expired_link: bool) -> String {
    if expired_link { "Link expired".into() } else { format!("Failed at {stopped_pct}%") }
}

/// Turns an engine failure reason into a sentence that says what happened and what to do.
pub fn failure_copy(reason: &str, expired_link: bool) -> String {
    let r = reason.to_lowercase();
    let http_code = r.split("http ").nth(1).and_then(|rest| rest.get(..3)).filter(|c| c.chars().all(|ch| ch.is_ascii_digit()));
    if expired_link {
        "The download link expired. Get a new link from the website, then refresh it here.".into()
    } else if http_code == Some("404") {
        "The file isn't on the server anymore (404). Check the link.".into()
    } else if let Some(code) = http_code {
        format!("The server refused the download (HTTP {code}). Try again later or use a new link.")
    } else if r.contains("refreshed link") {
        "The new link didn't work. Check it and try again.".into()
    } else if r.contains("probe") {
        "Couldn't reach this link. Check the address and your connection.".into()
    } else if r.contains("mismatch") {
        "That link points to a different file. Use a link to the same file.".into()
    } else if ["no space", "disk", "write", "create", "permission"].iter().any(|k| r.contains(k)) {
        "Haul couldn't save the file. Check there's free space and that the folder exists, then retry.".into()
    } else if ["timed out", "timeout", "stall", "connection", "reset"].iter().any(|k| r.contains(k)) {
        "The connection dropped. Check your internet connection, then retry.".into()
    } else {
        "The download stopped early. Retry to finish it.".into()
    }
}

fn seed_policy_chip(id: haul_core::DownloadId, current: SeedRatioPolicy, p: Palette) -> El {
    select_chip("drawer/seed-policy", None, current.label(), p, move |_, tx| {
        let menu = seed_policy_menu(current);
        tx.popup_menu(menu, "drawer/seed-policy", move |s: &mut HaulState, picked, _| {
            let Some(next) = picked.and_then(seed_policy_from_id) else {
                return;
            };
            if let Some(d) = s.downloads.iter_mut().find(|x| x.id == id)
                && let Some(t) = d.torrent.as_mut()
            {
                t.seed_policy = next;
            }
            s.send_engine(EngineCommand::SetTorrentSeedPolicy { id, policy: next });
        });
    })
}

pub fn seed_policy_menu(current: SeedRatioPolicy) -> PopupMenu {
    [SeedRatioPolicy::Immediate, SeedRatioPolicy::Ratio(1.0), SeedRatioPolicy::Ratio(2.0), SeedRatioPolicy::Unlimited]
        .into_iter()
        .fold(PopupMenu::new(), |menu, policy| {
            menu.item(PopupItem::new(policy.label(), policy.label()).checked(policy == current))
        })
}

pub fn seed_policy_from_id(id: &str) -> Option<SeedRatioPolicy> {
    [SeedRatioPolicy::Immediate, SeedRatioPolicy::Ratio(1.0), SeedRatioPolicy::Ratio(2.0), SeedRatioPolicy::Unlimited]
        .into_iter()
        .find(|policy| policy.label() == id)
}

fn category_chip(id: haul_core::DownloadId, current: CategoryId, p: Palette) -> El {
    let key = format!("drawer/cat/{id}");
    let anchor = key.clone();
    select_chip(key, Some(icons::category_icon(current)), current.label(), p, move |_, tx| {
        let menu = CategoryId::BUILTIN
            .into_iter()
            .fold(PopupMenu::new(), |menu, cat| menu.item(PopupItem::new(cat.label(), cat.label()).checked(cat == current)));
        tx.popup_menu(menu, anchor.as_str(), move |s: &mut HaulState, picked, _| {
            let Some(cat) = picked.and_then(|label| CategoryId::BUILTIN.into_iter().find(|c| c.label() == label)) else {
                return;
            };
            let folder = s.settings.category_folder(cat).to_owned();
            if let Some(d) = s.downloads.iter_mut().find(|x| x.id == id) {
                d.category = cat;
                d.save_dir = folder.clone();
            }
            s.send_engine(EngineCommand::UpdateDownloadCategory { id, category: cat, folder });
        });
    })
}

fn queue_chip(id: haul_core::DownloadId, current_name: String, p: Palette) -> El {
    let key = format!("drawer/queue/{id}");
    let anchor = key.clone();
    let current = current_name.clone();
    select_chip(key, None, current_name, p, move |s, tx| {
        let menu = s
            .settings
            .queues
            .iter()
            .fold(PopupMenu::new(), |menu, q| menu.item(PopupItem::new(&q.id, &q.name).checked(q.name == current)));
        tx.popup_menu(menu, anchor.as_str(), move |s: &mut HaulState, picked, _| {
            let Some(qid) = picked.map(str::to_owned) else {
                return;
            };
            if let Some(d) = s.downloads.iter_mut().find(|x| x.id == id) {
                d.queue_id = qid.clone();
            }
            s.send_engine(EngineCommand::UpdateDownloadQueue { id, queue_id: qid });
        });
    })
}

fn done_action_chip(id: haul_core::DownloadId, current: DoneAction, p: Palette) -> El {
    let key = format!("drawer/done/{id}");
    let anchor = key.clone();
    select_chip(key, None, current.label(), p, move |_, tx| {
        let menu = DoneAction::ALL
            .into_iter()
            .fold(PopupMenu::new(), |menu, a| menu.item(PopupItem::new(a.label(), a.label()).checked(a == current)));
        tx.popup_menu(menu, anchor.as_str(), move |s: &mut HaulState, picked, _| {
            let Some(act) = picked.and_then(|label| DoneAction::ALL.into_iter().find(|a| a.label() == label)) else {
                return;
            };
            if let Some(d) = s.downloads.iter_mut().find(|x| x.id == id) {
                d.done_action = act;
            }
            s.send_engine(EngineCommand::UpdateDownloadDoneAction { id, action: act });
        });
    })
}