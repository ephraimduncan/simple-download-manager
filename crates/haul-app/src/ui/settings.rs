//! Settings window: General, Categories, Browsers, Torrents and Queues tabs.

use haul_core::format::{contract_tilde, format_bytes, format_extensions_summary, format_speed};
use haul_core::model::{ClockTime, DoneAction, OtherFilesPolicy, QueueConfig};
use haul_engine::EngineCommand;
use rune::file_dialog::FileDialogOptions;
use rune::{ColorScheme, Cursor, Cx, El, Icon, PopupItem, PopupMenu, Spring, col, el, row, text};

use crate::app_state::{HaulState, SettingsTab};
use crate::icons::{
    self, CLOSE, GLOBE_12, PLUS_12, TAB_BROWSERS, TAB_CATEGORIES, TAB_GENERAL, TAB_SCHEDULER, TAB_TORRENTS,
};
use crate::theme::{Palette, ty};
use crate::ui::dialogs::modal_layers;
use crate::ui::drawer::{seed_policy_from_id, seed_policy_menu};
use crate::ui::widgets::{
    SegmentItem, divider, icon_btn, secondary_btn, segmented_control, select_chip, settings_card, toggle_switch,
};

pub fn settings_view(s: &HaulState, cx: &mut Cx<HaulState>) -> El {
    let p = Palette::of(s.is_dark(cx.system_dark()));
    let tabs = [
        (SettingsTab::General, &TAB_GENERAL),
        (SettingsTab::Categories, &TAB_CATEGORIES),
        (SettingsTab::Browsers, &TAB_BROWSERS),
        (SettingsTab::Torrents, &TAB_TORRENTS),
        (SettingsTab::Queues, &TAB_SCHEDULER),
    ];
    let tab_bar = tabs
        .into_iter()
        .fold(row().key("settings/tabs").w_full().h(76.0).gap(4.0).center().window_drag(), |bar, (tab, ic)| {
            bar.child(tab_button(tab, ic, s.settings_tab == tab, p))
        });

    let body = match s.settings_tab {
        SettingsTab::General => general_tab(s, p),
        SettingsTab::Categories => categories_tab(s, p),
        SettingsTab::Browsers => browsers_tab(s, p),
        SettingsTab::Torrents => torrents_tab(s, p),
        SettingsTab::Queues => queues_tab(s, p),
    };

    let mut root = el()
        .key("settings/root")
        .w_full()
        .fill(p.bg)
        .motion(Spring::NONE)
        .child(
            col()
                .w_full()
                .child(tab_bar)
                .child(divider(p))
                .child(col().key("settings/body").w_full().px(24.0).pt(20.0).pb(24.0).gap(22.0).instant_changes().child(body)),
        );
    if let Some((scrim, layer)) = modal_layers(s, p) {
        root = root.child(scrim).child(layer);
    }
    root
}

fn tab_button(tab: SettingsTab, ic: &'static Icon, active: bool, p: Palette) -> El {
    let b = col()
        .key(format!("settings/tab/{tab:?}"))
        .role("tab")
        .label(tab.label())
        .checked(active)
        .focusable(true)
        .keyboard_focus_only()
        .cursor(Cursor::Pointer)
        .no_window_drag()
        .size(76.0, 52.0)
        .radius(10.0)
        .continuous_corners()
        .gap(5.0)
        .center()
        .on_press(move |s: &mut HaulState| s.settings_tab = tab)
        .child(icons::glyph(ic, 16.0, if active { p.accent } else { p.faint }))
        .child(text(tab.label()).font(ty::LABEL_MED).color(if active { p.ink } else { p.muted }).a11y_hidden());
    if active { b.fill(p.selected) } else { b.hover(p.hover) }
}

/// A titled group of rows, with an optional footnote under it.
fn section(title: &'static str, card: El, footnote: Option<String>, p: Palette) -> El {
    let mut block = col()
        .w_full()
        .gap(8.0)
        .child(text(title).w_full().px(16.0).font(ty::META_SEMI).color(p.muted))
        .child(card);
    if let Some(note) = footnote {
        block = block.child(text(note).w_full().px(16.0).wrap().font(ty::META).color(p.muted));
    }
    block
}

fn setting_row(label: &'static str, control: El, p: Palette) -> El {
    row()
        .w_full()
        .min_h(40.0)
        .gap(12.0)
        .center_y()
        .child(text(label).grow(1.0).min_w(0.0).font(ty::BODY).color(p.ink))
        .child(control)
}

fn switch_row(key: &'static str, label: &'static str, on: bool, p: Palette, toggle: fn(&mut HaulState)) -> El {
    setting_row(
        label,
        toggle_switch(key, on, label, p, move |s, _| {
            toggle(s);
            s.send_engine(EngineCommand::UpdateSettings(s.settings.clone()));
        }),
        p,
    )
}

/// A plain row that runs an action, such as "New rule…".
fn add_row(key: &'static str, label: &'static str, p: Palette, on_press: impl Fn(&mut HaulState, &mut rune::Tx) + 'static) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .keyboard_focus_only()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(40.0)
        .gap(8.0)
        .center_y()
        .on_press_tx(on_press)
        .child(icons::glyph(&PLUS_12, 12.0, p.accent))
        .child(text(label).font(ty::BODY_MED).color(p.accent).a11y_hidden())
}

fn speed_limit_chip(key: &'static str, current: Option<u64>, choices: &'static [u64], p: Palette, apply: fn(&mut HaulState, Option<u64>)) -> El {
    let label = current.map_or_else(|| "Unlimited".into(), format_speed);
    select_chip(key, None, label, p, move |_, tx| {
        let menu = std::iter::once(0).chain(choices.iter().copied()).fold(PopupMenu::new(), |m, bps| {
            let name = if bps == 0 { "Unlimited".to_owned() } else { format_speed(bps) };
            m.item(PopupItem::new(bps.to_string(), name).checked(current.unwrap_or(0) == bps))
        });
        tx.popup_menu(menu, key, move |s: &mut HaulState, picked, _| {
            if let Some(bps) = picked.and_then(|v| v.parse::<u64>().ok()) {
                apply(s, (bps > 0).then_some(bps));
                s.send_engine(EngineCommand::UpdateSettings(s.settings.clone()));
            }
        });
    })
}

fn general_tab(s: &HaulState, p: Palette) -> El {
    let conns = s.settings.default_connections;
    let downloads = settings_card(
        "settings/gen-dl",
        p,
        vec![
            setting_row(
                "Connections per download",
                select_chip("settings/gen-conns", None, conns.to_string(), p, move |_, tx| {
                    let menu = [16u8, 8, 4, 2, 1]
                        .into_iter()
                        .fold(PopupMenu::new(), |m, n| m.item(PopupItem::new(n.to_string(), n.to_string()).checked(n == conns)));
                    tx.popup_menu(menu, "settings/gen-conns", |s: &mut HaulState, picked, _| {
                        if let Some(n) = picked.and_then(|v| v.parse::<u8>().ok()) {
                            s.settings.default_connections = n;
                            s.send_engine(EngineCommand::UpdateSettings(s.settings.clone()));
                        }
                    });
                }),
                p,
            ),
            setting_row(
                "Download speed limit",
                speed_limit_chip("settings/gen-limit", s.settings.global_download_limit_bps, &[5_000_000, 10_000_000, 25_000_000, 50_000_000], p, |s, v| {
                    s.settings.global_download_limit_bps = v
                }),
                p,
            ),
            switch_row("settings/gen-clip", "Offer to download copied links", s.settings.clipboard_watch, p, |s| {
                s.settings.clipboard_watch = !s.settings.clipboard_watch
            }),
        ],
    );

    let theme_item = |key: &'static str, label: &'static str, scheme: ColorScheme| -> SegmentItem {
        (
            key,
            label.into(),
            s.appearance == scheme,
            Box::new(move |s: &mut HaulState, tx| {
                s.appearance = scheme;
                tx.set_color_scheme(scheme);
            }),
        )
    };
    let login = s.settings.launch_at_login;
    let app = settings_card(
        "settings/gen-app",
        p,
        vec![
            setting_row(
                "Appearance",
                segmented_control(
                    "settings/gen-theme",
                    p,
                    vec![
                        theme_item("t-sys", "System", ColorScheme::System),
                        theme_item("t-light", "Light", ColorScheme::Light),
                        theme_item("t-dark", "Dark", ColorScheme::Dark),
                    ],
                ),
                p,
            ),
            switch_row("settings/gen-menu", "Show download speed in the menu bar", s.settings.show_menu_bar, p, |s| {
                s.settings.show_menu_bar = !s.settings.show_menu_bar
            }),
            setting_row(
                "Open Haul at login",
                toggle_switch("settings/gen-login", login, "Open Haul at login", p, |s, _| {
                    let target = !s.settings.launch_at_login;
                    s.settings.launch_at_login = target;
                    s.send_engine(EngineCommand::UpdateSettings(s.settings.clone()));
                    let _ = rune::task::spawn("login-item", move || {
                        let _ = rune::set_login_item(target);
                    });
                }),
                p,
            ),
        ],
    );

    col()
        .w_full()
        .gap(22.0)
        .child(section("Downloads", downloads, None, p))
        .child(section("Application", app, None, p))
}

fn categories_tab(s: &HaulState, p: Palette) -> El {
    let home = directories::BaseDirs::new().map(|b| b.home_dir().to_string_lossy().into_owned());

    let category_rows = s
        .settings
        .categories
        .iter()
        .enumerate()
        .map(|(idx, cat)| {
            let cat_id = cat.id;
            let home = home.clone();
            row()
                .key(format!("settings/cat/{idx}"))
                .w_full()
                .h(40.0)
                .gap(10.0)
                .center_y()
                .child(row().w(14.0).center().child(icons::glyph(icons::category_icon(cat_id), 12.0, p.faint)))
                .child(text(cat_id.label()).w(88.0).font(ty::BODY_MED).color(p.ink))
                .child(text(format_extensions_summary(&cat.extensions, 4)).grow(1.0).min_w(0.0).truncate().font(ty::META).color(p.muted))
                .child(
                    select_chip(format!("settings/cat-dir/{idx}"), None, cat.folder.clone(), p, move |_, tx| {
                        let mut opts = FileDialogOptions::new();
                        opts.title = format!("Choose a folder for {}", cat_id.label());
                        let home = home.clone();
                        tx.open_folder(opts, move |s: &mut HaulState, res, _| {
                            if let Ok(Some(dir)) = res {
                                let display = contract_tilde(&dir.to_string_lossy(), home.as_deref());
                                if let Some(c) = s.settings.categories.iter_mut().find(|c| c.id == cat_id) {
                                    c.folder = display;
                                }
                                s.send_engine(EngineCommand::UpdateSettings(s.settings.clone()));
                            }
                        });
                    })
                    .max_w(210.0),
                )
        })
        .collect();

    let mut rule_rows: Vec<El> = s
        .settings
        .site_rules
        .iter()
        .map(|rule| {
            let rid = rule.id;
            row()
                .key(format!("settings/rule/{rid}"))
                .w_full()
                .h(40.0)
                .gap(10.0)
                .center_y()
                .child(row().w(14.0).center().child(icons::glyph(&GLOBE_12, 12.0, p.faint)))
                .child(text(rule.host.clone()).w(120.0).truncate().font(ty::BODY_MED).color(p.ink))
                .child(text(rule.summary.clone()).grow(1.0).min_w(0.0).truncate().font(ty::META).color(p.muted))
                .child(icon_btn(format!("settings/rule-delete/{rid}"), &CLOSE, 10.0, 24.0, p.faint, false, "Delete rule", p, move |s, _| {
                    s.settings.site_rules.retain(|r| r.id != rid);
                    s.send_engine(EngineCommand::RemoveSiteRule(rid));
                }))
        })
        .collect();
    rule_rows.push(add_row("settings/add-rule", "New rule…", p, |s, tx| s.open_add_site_rule_modal(tx)));

    let other = s.settings.other_files;
    let other_row = setting_row(
        "Files that match no category",
        select_chip("settings/other-policy", None, other.label(), p, move |_, tx| {
            let menu = PopupMenu::new()
                .item(PopupItem::new("ask", OtherFilesPolicy::AskEachTime.label()).checked(other == OtherFilesPolicy::AskEachTime))
                .item(PopupItem::new("default", OtherFilesPolicy::DefaultFolder.label()).checked(other == OtherFilesPolicy::DefaultFolder));
            tx.popup_menu(menu, "settings/other-policy", |s: &mut HaulState, picked, _| {
                s.settings.other_files = match picked {
                    Some("ask") => OtherFilesPolicy::AskEachTime,
                    Some("default") => OtherFilesPolicy::DefaultFolder,
                    _ => return,
                };
                s.send_engine(EngineCommand::UpdateSettings(s.settings.clone()));
            });
        }),
        p,
    );

    col()
        .w_full()
        .gap(22.0)
        .child(section("Categories", settings_card("settings/cat-card", p, category_rows), None, p))
        .child(section(
            "Site rules",
            settings_card("settings/rules-card", p, rule_rows),
            Some("Site rules are checked before categories.".into()),
            p,
        ))
        .child(section("Other files", settings_card("settings/other-card", p, vec![other_row]), None, p))
}

fn browsers_tab(s: &HaulState, p: Palette) -> El {
    let capture = settings_card(
        "settings/br-capture",
        p,
        vec![
            switch_row("settings/br-catch", "Send browser downloads to Haul", s.settings.catch_browser_downloads, p, |s| {
                s.settings.catch_browser_downloads = !s.settings.catch_browser_downloads
            }),
            switch_row("settings/br-video", "Show a Download button on videos", s.settings.browser_show_video_button, p, |s| {
                s.settings.browser_show_video_button = !s.settings.browser_show_video_button
            }),
            setting_row(
                "Skip files smaller than",
                text(format_bytes(s.settings.browser_min_file_size_bytes)).font(ty::NUM).color(p.muted),
                p,
            ),
        ],
    );

    let status = |kind: haul_core::protocol::BrowserKind| {
        let connected = s.connected_browsers.iter().any(|(b, _)| *b == kind);
        let (label, color) = if connected { ("Connected", p.accent) } else { ("Not connected", p.muted) };
        text(label).font(ty::BODY).color(color)
    };
    let setup_status = s.settings_host_status.clone();
    let setting_up = setup_status.as_deref() == Some(SETTING_UP);
    let setup = row()
        .w_full()
        .min_h(48.0)
        .gap(12.0)
        .center_y()
        .child(
            text(setup_status.unwrap_or_else(|| "Chrome and Firefox need a one-time setup to connect.".into()))
                .grow(1.0)
                .min_w(0.0)
                .wrap()
                .font(ty::META)
                .color(p.muted),
        )
        .child(
            secondary_btn("settings/br-install", None, if setting_up { "Setting up…" } else { "Set up browsers" }, p, move |s, _| {
                if setting_up {
                    return;
                }
                s.settings_host_status = Some(SETTING_UP.into());
                let handle = s.main_window.clone();
                let _ = rune::task::spawn("install-native-host", move || {
                    let ok = std::env::current_exe()
                        .ok()
                        .and_then(|exe| exe.parent().map(|d| d.join("haul-native-host")))
                        .and_then(|host| std::process::Command::new(host).arg("--install-manifests").status().ok())
                        .is_some_and(|status| status.success());
                    let msg = if ok {
                        "Chrome and Firefox are set up. Restart them to connect."
                    } else {
                        "Couldn't set up Chrome and Firefox. Try again, or reinstall Haul."
                    };
                    if let Some(h) = handle {
                        h.update(move |s, _| s.settings_host_status = Some(msg.into()));
                    }
                });
            }),
        );
    let extensions = settings_card(
        "settings/br-hosts",
        p,
        vec![
            setting_row("Chrome", status(haul_core::protocol::BrowserKind::Chrome), p),
            setting_row("Firefox", status(haul_core::protocol::BrowserKind::Firefox), p),
            setting_row("Safari", status(haul_core::protocol::BrowserKind::Safari), p),
            setup,
        ],
    );

    col()
        .w_full()
        .gap(22.0)
        .child(section("Capture", capture, None, p))
        .child(section("Browser extensions", extensions, None, p))
}

const SETTING_UP: &str = "Setting up Chrome and Firefox…";

fn torrents_tab(s: &HaulState, p: Palette) -> El {
    let policy = s.settings.default_seed_policy;
    let card = settings_card(
        "settings/tor-card",
        p,
        vec![
            switch_row("settings/tor-play", "Play videos before they finish", s.settings.default_play_early, p, |s| {
                s.settings.default_play_early = !s.settings.default_play_early
            }),
            setting_row(
                "Stop seeding",
                select_chip("settings/tor-seed", None, policy.label(), p, move |_, tx| {
                    tx.popup_menu(seed_policy_menu(policy), "settings/tor-seed", |s: &mut HaulState, picked, _| {
                        if let Some(next) = picked.and_then(seed_policy_from_id) {
                            s.settings.default_seed_policy = next;
                            s.send_engine(EngineCommand::UpdateSettings(s.settings.clone()));
                        }
                    });
                }),
                p,
            ),
            setting_row(
                "Upload speed limit",
                speed_limit_chip("settings/tor-up", s.settings.global_upload_limit_bps, &[1_000_000, 2_000_000, 5_000_000], p, |s, v| {
                    s.settings.global_upload_limit_bps = v
                }),
                p,
            ),
        ],
    );
    col().w_full().child(section(
        "BitTorrent",
        card,
        Some("Playing early downloads pieces in order, which can be a little slower overall.".into()),
        p,
    ))
}

fn queues_tab(s: &HaulState, p: Palette) -> El {
    let mut rows: Vec<El> = s.settings.queues.iter().enumerate().map(|(idx, q)| queue_row(idx, q, p)).collect();
    rows.push(add_row("settings/add-queue", "New queue…", p, |s, tx| s.open_add_queue_modal(tx)));
    col().w_full().child(section(
        "Queues",
        settings_card("settings/queues-card", p, rows),
        Some("A scheduled queue only downloads during its hours.".into()),
        p,
    ))
}

const WINDOWS: [(u8, u8); 3] = [(1, 7), (0, 6), (23, 7)];

fn queue_row(idx: usize, q: &QueueConfig, p: Palette) -> El {
    let qid = q.id.clone();
    let schedule: El = match q.start_time {
        Some(start) => {
            let stop = q.stop_time.map(|t| format!("–{}", t.format_short())).unwrap_or_default();
            let key = format!("settings/q-window/{idx}");
            let anchor = key.clone();
            let qid = qid.clone();
            select_chip(key, None, format!("{}{stop}", start.format_short()), p, move |_, tx| {
                let menu = WINDOWS.into_iter().fold(PopupMenu::new(), |m, (a, b)| {
                    let label = format!("{a}:00–{b}:00");
                    m.item(PopupItem::new(label.clone(), label).checked(start.hour == a))
                });
                let qid = qid.clone();
                tx.popup_menu(menu, anchor.as_str(), move |s: &mut HaulState, picked, _| {
                    let Some((a, b)) = WINDOWS.into_iter().find(|(a, b)| picked == Some(format!("{a}:00–{b}:00").as_str())) else {
                        return;
                    };
                    if let Some(q) = s.settings.queues.iter_mut().find(|q| q.id == qid) {
                        q.start_time = Some(ClockTime::new(a, 0));
                        q.stop_time = Some(ClockTime::new(b, 0));
                        s.send_engine(EngineCommand::UpdateSettings(s.settings.clone()));
                    }
                });
            })
        }
        None => text("Runs anytime").font(ty::BODY).color(p.muted),
    };

    let done = q.done_action;
    let done_key = format!("settings/q-done/{idx}");
    let done_anchor = done_key.clone();
    let done_chip = select_chip(done_key, None, done.label(), p, move |_, tx| {
        let menu = DoneAction::ALL
            .into_iter()
            .fold(PopupMenu::new(), |m, a| m.item(PopupItem::new(a.label(), a.label()).checked(a == done)));
        let qid = qid.clone();
        tx.popup_menu(menu, done_anchor.as_str(), move |s: &mut HaulState, picked, _| {
            if let Some(act) = picked.and_then(|label| DoneAction::ALL.into_iter().find(|a| a.label() == label))
                && let Some(q) = s.settings.queues.iter_mut().find(|q| q.id == qid)
            {
                q.done_action = act;
                s.send_engine(EngineCommand::UpdateSettings(s.settings.clone()));
            }
        });
    });

    row()
        .key(format!("settings/queue/{idx}"))
        .w_full()
        .h(44.0)
        .gap(10.0)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(text(q.name.clone()).truncate().font(ty::BODY_MED).color(p.ink))
                .child(text(format!("{} at a time", q.max_concurrent)).font(ty::META).color(p.muted)),
        )
        .child(schedule)
        .child(done_chip)
}