//! Simple Download Manager: a native macOS download manager built in Rust on Rune.
//!
//! Run interactively: `cargo run -p sdm-app`
//! Snapshot headlessly: `cargo run -p sdm-app -- --snap out.png --scene downloads-light --theme light --chrome`

#![forbid(unsafe_code)]

mod actions;
mod app_state;
mod demo;
mod icons;
mod theme;
mod ui;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use sdm_core::CategoryId;
use sdm_core::model::SeedRatioPolicy;
use sdm_core::state::modal::{
    AddDownloadDialog, AddTorrentDialog, ModalState, ProbeStatus, RefreshLinkDialog, StartTiming,
};
use sdm_engine::{AppPaths, EngineCommand, start_engine};
use rune::file_dialog::FileDialogOptions;
use rune::{
    App, AppSpec, ColorScheme, Key, KeyEvent, MacColorSpace, MacWindowOptions, MenuItem,
    SharedWindowSpec, Shortcut, Titlebar, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec, Tx,
    WindowOptions,
};
use uuid::Uuid;

use crate::app_state::{AppState, SettingsTab};
use crate::demo::paper_demo_state;
use crate::ui::main_view;
use crate::ui::menubar::menubar_view;
use crate::ui::settings::settings_view;
use crate::ui::table::open_add_from_clipboard;

fn poll(s: &mut AppState, now: f64, tx: &mut Tx) -> bool {
    let mut changed = s.drain_engine_events(tx);

    // Low-cadence clipboard link check (every 1.5s, strictly non-blocking via Tx::read_clipboard).
    if s.engine.is_some()
        && s.settings.clipboard_watch
        && now - s.last_clipboard_poll >= 1.5
    {
        s.last_clipboard_poll = now;
        tx.read_clipboard(|s: &mut AppState, content, tx| {
            let txt = content.text().trim().to_owned();
            if !txt.is_empty() {
                s.handle_clipboard_text(txt, tx);
            }
        });
        tx.wake_at(now + 1.5);
        changed = true;
    }

    if let Some((_, copied_at)) = s.link_copied {
        if now - copied_at >= 1.5 {
            s.link_copied = None;
            tx.animated();
            changed = true;
        } else {
            tx.wake_at(copied_at + 1.5);
        }
    }

    changed
}

fn on_key_capture(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let modal_open = !matches!(s.modal, ModalState::Closed);
    if ev.mods.cmd && !modal_open {
        if ev.is_command('n') && !ev.mods.alt {
            open_add_from_clipboard(s, tx);
            return true;
        }
        if ev.is_command('i') && !ev.mods.alt {
            s.toggle_drawer(tx);
            return true;
        }
        if ev.is_command('f') && !ev.mods.alt {
            tx.focus("main/search-input", false);
            return true;
        }
        if ev.is_command('p') && ev.mods.alt {
            s.toggle_pause_all();
            return true;
        }
        if ev.is_command(',') {
            if let Some(ref sw) = s.settings_window {
                sw.open();
                sw.focus();
            }
            return true;
        }
        if ev.is_command('o') {
            pick_torrent_file(tx);
            return true;
        }
    }
    false
}

fn on_key(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !matches!(s.modal, ModalState::Closed) {
        if ev.key == Key::Escape {
            s.close_modal();
            return true;
        }
        return false;
    }
    if tx.text_focused() {
        if ev.key == Key::Escape {
            tx.blur();
            return true;
        }
        return false;
    }
    // Keyboard actions land at once: no animation on selection, pause or remove.
    let handled = match &ev.key {
        Key::Text(t) if t == " " => {
            s.toggle_pause_selected();
            true
        }
        Key::Up => {
            s.next_row(-1, tx);
            true
        }
        Key::Down => {
            s.next_row(1, tx);
            true
        }
        Key::Backspace | Key::Delete if ev.mods.cmd => {
            if let Some(id) = s.selected_id {
                s.request_remove(id);
            }
            true
        }
        _ => false,
    };
    if handled {
        tx.instant();
    }
    handled
}

fn pick_torrent_file(tx: &mut Tx) {
    let opts = FileDialogOptions::new().filter("Torrent files", &["torrent"]);
    tx.open_files(opts, |s: &mut AppState, res, tx| {
        if let Ok(Some(paths)) = res {
            s.import_dropped_files(&paths, tx);
        }
    });
}

/// Template menu bar icon: an arrow dropping into a tray, drawn as an antialiased vector.
fn build_tray_icon() -> TrayIcon {
    const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 18 18"><g fill="none" stroke="black" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M9 2.75v8.5"/><path d="M5.5 8l3.5 3.5L12.5 8"/><path d="M3 11.5v2.25c0 .69.56 1.25 1.25 1.25h9.5c.69 0 1.25-.56 1.25-1.25V11.5"/></g></svg>"#;
    let (w, h, px) = rune::image::svg_rgba(SVG.as_bytes(), 36).expect("the tray icon SVG is valid");
    TrayIcon::rgba(w, h, px).template(true)
}

fn scene_downloads(s: &mut AppState, dark: bool) {
    *s = paper_demo_state(dark);
}

fn scene_torrent_drawer(s: &mut AppState, dark: bool) {
    *s = paper_demo_state(dark);
    s.selected_id = Some(Uuid::from_u128(2));
    s.drawer_open = true;
}

fn scene_finished_drawer(s: &mut AppState, dark: bool) {
    *s = paper_demo_state(dark);
    s.selected_id = Some(Uuid::from_u128(7));
    s.drawer_open = true;
}

fn scene_table_wide(s: &mut AppState, dark: bool) {
    *s = paper_demo_state(dark);
    s.drawer_open = false;
    s.selected_id = None;
}

fn scene_add_download(s: &mut AppState, dark: bool) {
    *s = paper_demo_state(dark);
    s.drawer_open = false;
    s.selected_id = None;
    let url = "https://devstreaming-cdn.apple.com/videos/wwdc/2025/256/256_hd_whats_new_in_swiftui.mp4";
    s.url_edit = rune::TextEdit::new(url);
    s.modal = ModalState::AddDownload(AddDownloadDialog {
        url: url.into(),
        from_clipboard: true,
        category: CategoryId::Video,
        folder: "~/Downloads/Video".into(),
        start: StartTiming::Now,
        connections: 16,
        expected_sha256: String::new(),
        probe: ProbeStatus::Ready {
            filename: "256_hd_whats_new_in_swiftui.mp4".into(),
            size_bytes: Some(2_410_000_000),
            supports_ranges: true,
        },
    });
}

fn scene_add_torrent(s: &mut AppState, dark: bool) {
    *s = paper_demo_state(dark);
    s.drawer_open = false;
    s.selected_id = None;
    let files = s
        .downloads
        .iter()
        .find_map(|d| d.torrent.as_ref().map(|t| t.files.clone()))
        .unwrap_or_default();
    s.modal = ModalState::AddTorrent(AddTorrentDialog {
        uri: "magnet:?xt=urn:btih:spritefright2025".into(),
        torrent_file_path: None,
        name: "sprite-fright".into(),
        source_label: "Magnet link from Firefox".into(),
        peers_found: 44,
        root_folder: Some("sprite-fright".into()),
        files,
        play_early: true,
        seed_policy: SeedRatioPolicy::Ratio(2.0),
        category: CategoryId::Video,
        folder: "~/Downloads/Video".into(),
        loading_attempt: None,
        error: None,
    });
}

fn scene_refresh_link(s: &mut AppState, dark: bool) {
    *s = paper_demo_state(dark);
    s.drawer_open = false;
    let id = Uuid::from_u128(6);
    s.refresh_url_edit = rune::TextEdit::new("https://releases.obsidian.md/fresh/Obsidian-1.9.12.dmg");
    s.modal = ModalState::RefreshLink(RefreshLinkDialog {
        download_id: id,
        filename: "Obsidian-1.9.12.dmg".into(),
        old_url: "https://github.com/obsidianmd/obsidian-releases/releases/download/v1.9.12/Obsidian-1.9.12.dmg".into(),
        new_url: "https://releases.obsidian.md/fresh/Obsidian-1.9.12.dmg".into(),
        already_downloaded: 116_480_000,
        total_bytes: Some(182_000_000),
        error: None,
    });
}

fn scene_settings(s: &mut AppState, tab: SettingsTab, dark: bool) {
    *s = paper_demo_state(dark);
    s.settings_tab = tab;
}

fn main() {
    rune::prewarm_gpu();
    rune::set_app_id("com.ephraimduncan.simpledownloadmanager");

    let spec = AppSpec::<AppState> {
        title: "Simple Download Manager",
        size: (1440.0, 900.0),
        min_size: Some((880.0, 560.0)),
        init: AppState::new_empty,
        view: main_view,
        // macOS CoreText resolves "System Font" directly to SF Pro (SFNS.ttf).
        families: ("System Font, Inter", "ui-monospace"),
        poll: Some(poll),
        on_key: Some(on_key),
        scenes: &[
            ("downloads-light", |s| scene_downloads(s, false)),
            ("downloads-dark", |s| scene_downloads(s, true)),
            ("torrent-drawer-light", |s| scene_torrent_drawer(s, false)),
            ("torrent-drawer-dark", |s| scene_torrent_drawer(s, true)),
            ("finished-drawer-light", |s| scene_finished_drawer(s, false)),
            ("finished-drawer-dark", |s| scene_finished_drawer(s, true)),
            ("table-wide-light", |s| scene_table_wide(s, false)),
            ("table-wide-dark", |s| scene_table_wide(s, true)),
            ("add-download-light", |s| scene_add_download(s, false)),
            ("add-download-dark", |s| scene_add_download(s, true)),
            ("add-torrent-light", |s| scene_add_torrent(s, false)),
            ("add-torrent-dark", |s| scene_add_torrent(s, true)),
            ("refresh-link-light", |s| scene_refresh_link(s, false)),
            ("refresh-link-dark", |s| scene_refresh_link(s, true)),
            ("settings-categories-light", |s| scene_settings(s, SettingsTab::Categories, false)),
            ("settings-categories-dark", |s| scene_settings(s, SettingsTab::Categories, true)),
            ("settings-general-light", |s| scene_settings(s, SettingsTab::General, false)),
            ("settings-general-dark", |s| scene_settings(s, SettingsTab::General, true)),
            ("settings-browsers-light", |s| scene_settings(s, SettingsTab::Browsers, false)),
            ("settings-browsers-dark", |s| scene_settings(s, SettingsTab::Browsers, true)),
            ("settings-torrents-light", |s| scene_settings(s, SettingsTab::Torrents, false)),
            ("settings-torrents-dark", |s| scene_settings(s, SettingsTab::Torrents, true)),
            ("settings-queues-light", |s| scene_settings(s, SettingsTab::Queues, false)),
            ("settings-queues-dark", |s| scene_settings(s, SettingsTab::Queues, true)),
            ("menubar-light", |s| scene_downloads(s, false)),
            ("menubar-dark", |s| scene_downloads(s, true)),
        ],
        ..AppSpec::new("Simple Download Manager", (1440.0, 900.0), AppState::new_empty, main_view)
    };

    let mut app = App::new(spec)
        .color_scheme(ColorScheme::System)
        .titlebar(Titlebar::new(52.0).traffic_lights(22.0, 19.0))
        .macos_window(
            MacWindowOptions::default()
                .accepts_first_mouse(true)
                .show_title(false)
                .color_space(MacColorSpace::Srgb),
        )
        .keep_running()
        .on_key_capture(on_key_capture)
        .on_open_url(|s, url, tx| {
            let u = url.to_owned();
            if u.starts_with("magnet:?") {
                s.open_add_torrent_modal(u, None, "Magnet link".into(), tx);
            } else if u.starts_with("http://") || u.starts_with("https://") {
                s.open_add_download_modal(Some(u), false, tx);
            }
        })
        .on_open_files(|s, paths, tx| {
            s.import_dropped_files(paths, tx);
        })
        .on_quit(|s, _| {
            s.send_engine(EngineCommand::Shutdown);
        })
        .menu_item(
            MenuItem::new("Settings…", |s: &mut AppState, _| {
                if let Some(ref sw) = s.settings_window {
                    sw.open();
                    sw.focus();
                }
            })
            .id("sdm.settings")
            .key_equivalent("cmd+,".parse::<Shortcut>().expect("valid shortcut")),
        )
        .menu_item(
            MenuItem::new("Add Download…", |s: &mut AppState, tx| open_add_from_clipboard(s, tx))
                .menu("File")
                .key_equivalent("cmd+n".parse::<Shortcut>().expect("valid shortcut")),
        )
        .menu_item(
            MenuItem::new("Open Torrent…", |_, tx| pick_torrent_file(tx))
                .menu("File")
                .key_equivalent("cmd+o".parse::<Shortcut>().expect("valid shortcut")),
        )
        .menu_item(
            MenuItem::new("Details Panel", |s: &mut AppState, tx| s.toggle_drawer(tx))
            .menu("View")
            .key_equivalent("cmd+i".parse::<Shortcut>().expect("valid shortcut")),
        )
        .menu_item(
            MenuItem::new("Pause or Resume All", |s: &mut AppState, _| s.toggle_pause_all())
                .menu("Downloads")
                .key_equivalent("cmd+alt+p".parse::<Shortcut>().expect("valid shortcut")),
        );

    let app_handle = app.handle();
    let main_handle = app_handle.clone();

    let settings_window = app.shared_window(
        SharedWindowSpec::new("settings", "Settings", (600.0, 480.0), settings_view)
            .titlebar(Titlebar::new(76.0).traffic_lights(20.0, 20.0))
            .fit_content_height()
            .configured_options(
                WindowOptions {
                    visible: false,
                    resizable: true,
                    min_size: Some((560.0, 280.0)),
                    ..WindowOptions::default()
                }
                .macos(MacWindowOptions::default().show_title(false).color_space(MacColorSpace::Srgb)),
            )
            .keep_running(),
    );

    let menubar_window = app.shared_window(
        SharedWindowSpec::new("menubar", "Simple Download Manager", (300.0, 266.0), menubar_view)
            .configured_options(
                WindowOptions::launcher_panel()
                    .macos(|m| m.level(25).corner_radius(12.0).shadow(true)),
            )
            .keep_running()
            .fit_content_height()
            .on_focus(|s, focused, tx| {
                if !focused && s.menubar_open {
                    s.menubar_open = false;
                    tx.close_window();
                }
            })
            .on_key(|s, ev, tx| {
                if ev.key == Key::Escape {
                    s.menubar_open = false;
                    tx.close_window();
                    return true;
                }
                false
            }),
    );

    let tray_slot: Arc<Mutex<Option<Tray>>> = Arc::new(Mutex::new(None));
    let headless = rune::is_headless();

    if !headless {
        let tray_app = app_handle.clone();
        let tray_main = main_handle.clone();
        let tray_panel = menubar_window.clone();
        let tray_for_cb = tray_slot.clone();
        let spec = TraySpec::new("com.ephraimduncan.simpledownloadmanager", "", build_tray_icon())
            .tooltip("Simple Download Manager")
            .menu(vec![
                TrayItem::action("open", "Open Simple Download Manager"),
                TrayItem::action("add", "Add Download…"),
                TrayItem::action("pause_all", "Pause or Resume All"),
                TrayItem::Separator,
                TrayItem::action("quit", "Quit Simple Download Manager"),
            ]);
        if let Ok(tray) = Tray::new(spec, move |ev| match ev {
            TrayEvent::Activate { .. } => {
                let rect = tray_for_cb.lock().ok().and_then(|g| g.as_ref().and_then(Tray::rect));
                let panel = tray_panel.clone();
                tray_app.update(move |s, _| {
                    s.menubar_open = !s.menubar_open;
                    if s.menubar_open {
                        if let Some([x, y, w, h]) = rect {
                            let panel_x = x + w - 300;
                            let panel_y = y + h + 6;
                            panel.set_position((panel_x, panel_y));
                        }
                        panel.open();
                        panel.focus();
                    } else {
                        panel.hide();
                    }
                });
            }
            TrayEvent::Menu(id) => match id.as_str() {
                "open" => {
                    tray_main.open();
                    tray_main.focus();
                }
                "add" => {
                    tray_main.open();
                    tray_main.focus();
                    tray_app.update(open_add_from_clipboard);
                }
                "pause_all" => {
                    tray_app.update(|s, _| s.toggle_pause_all());
                }
                "quit" => tray_app.quit(),
                _ => {}
            },
            _ => {}
        }) {
            *tray_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(tray);
        }
    }

    let ready_handle = app_handle.clone();
    let tray_for_init = tray_slot.clone();
    let sw_for_init = settings_window.clone();
    let mb_for_init = menubar_window.clone();
    let mw_for_init = main_handle.clone();

    app.init(move || {
        let mut s = AppState::new_empty();
        s.settings_window = Some(sw_for_init.clone());
        s.menubar_window = Some(mb_for_init.clone());
        s.main_window = Some(mw_for_init.clone());
        s.tray = tray_for_init.clone();
        s
    })
    .on_ready(move |_| {
        // Start slow background work (disk persistence load, HTTP/BitTorrent engine, IPC socket)
        // after frame 1 per Rune AGENTS.md.
        let wake_handle = ready_handle.clone();
        let wake = Arc::new(move || {
            wake_handle.update(|_, tx| tx.wake_after(Duration::ZERO));
        });
        let engine = start_engine(AppPaths::default_macos(), wake);
        ready_handle.update(move |s, tx| {
            s.engine = Some(engine);
            tx.wake_after(Duration::from_millis(200));
        });
    })
    .run();

    drop(tray_slot.lock().unwrap_or_else(|e| e.into_inner()).take());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_state::SidebarFilter;
    use sdm_core::state::download::DownloadState;
    use rune::{Env, Mods, Runtime};

    #[test]
    fn clicking_row_selects_download_and_drawer_toggle_works() {
        let mut s = paper_demo_state(false);
        s.drawer_open = true;
        let mut rt = Runtime::new(s, main_view, (1440.0, 900.0), Env::new(false, 2.0));
        rt.frame(0.0);
        assert!(rt.find("drawer").is_some());

        let (x, y) = rt.find("main/drawer-btn").expect("drawer toggle");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(!rt.state.drawer_open);
        assert!(rt.find("drawer").is_none());
    }

    #[test]
    fn keyboard_shortcuts_control_modals_drawer_pause_and_selection() {
        let s = paper_demo_state(false);
        let mut rt = Runtime::new(s, main_view, (1440.0, 900.0), Env::new(false, 2.0));
        rt.on_key = Some(|s, ev, tx| on_key_capture(s, ev, tx) || on_key(s, ev, tx));
        rt.frame(0.0);

        let cmd = |c: char, alt: bool| KeyEvent {
            key: Key::Command(c),
            mods: Mods { cmd: true, alt, ..Mods::default() },
        };

        // ⌘N opens Add Download modal; Escape closes it.
        rt.key(cmd('n', false));
        rt.frame(0.0);
        assert!(matches!(rt.state.modal, ModalState::AddDownload(_)));
        assert!(rt.find("modal/add-download").is_some());

        rt.key(Key::Escape.into());
        rt.frame(0.0);
        assert!(matches!(rt.state.modal, ModalState::Closed));

        // ⌘I toggles drawer off and back on.
        rt.key(cmd('i', false));
        rt.frame(0.0);
        assert!(!rt.state.drawer_open);
        rt.key(cmd('i', false));
        rt.frame(0.0);
        assert!(rt.state.drawer_open);

        // Space pauses selected active download, Space again resumes it.
        let sel = rt.state.selected_id.expect("selected");
        rt.key(Key::Text(" ".into()).into());
        rt.frame(0.0);
        assert_eq!(rt.state.selected_download().unwrap().state, DownloadState::Paused);
        rt.key(Key::Text(" ".into()).into());
        rt.frame(0.0);
        assert!(rt.state.selected_download().unwrap().is_active());

        // Down arrow moves selection to next row.
        rt.key(Key::Down.into());
        rt.frame(0.0);
        assert_ne!(rt.state.selected_id, Some(sel));

        // ⌥⌘P toggles Pause all.
        rt.key(cmd('p', true));
        rt.frame(0.0);
        assert!(rt.state.paused_all);
    }

    #[test]
    fn sidebar_filters_and_search_narrow_table_rows() {
        let s = paper_demo_state(false);
        let mut rt = Runtime::new(s, main_view, (1440.0, 900.0), Env::new(false, 2.0));
        rt.frame(0.0);

        let (x, y) = rt.find("nav/failed").expect("failed nav");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert_eq!(rt.state.filter, SidebarFilter::Failed);
        let rows: Vec<_> = rt.state.grouped_rows().into_iter().flat_map(|g| g.rows).collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0], Uuid::from_u128(6)); // Obsidian failed row

        let (x, y) = rt.find("nav/cat/Video").expect("video nav");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert_eq!(rt.state.filter, SidebarFilter::Category(CategoryId::Video));
        let video_count: usize = rt.state.grouped_rows().iter().map(|g| g.rows.len()).sum();
        assert_eq!(video_count, 4);

        // Search narrows further.
        rt.state.search_edit = rune::TextEdit::new("Sprite");
        rt.frame(0.0);
        let filtered: Vec<_> = rt.state.grouped_rows().into_iter().flat_map(|g| g.rows).collect();
        assert_eq!(filtered, vec![Uuid::from_u128(2)]);
    }

    #[test]
    fn refresh_link_dialog_preserves_downloaded_bytes() {
        let s = paper_demo_state(false);
        let mut rt = Runtime::new(s, main_view, (1440.0, 900.0), Env::new(false, 2.0));
        rt.frame(0.0);

        let retry_key = format!("row/retry/{}", Uuid::from_u128(6));
        let (x, y) = rt.find(&retry_key).expect("retry button on failed row");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        match &rt.state.modal {
            ModalState::RefreshLink(dlg) => {
                assert_eq!(dlg.download_id, Uuid::from_u128(6));
                assert_eq!(dlg.already_downloaded, 116_480_000);
            }
            other => panic!("expected RefreshLink modal, got {other:?}"),
        }
    }

    #[test]
    fn settings_tabs_and_appearance_switch_work() {
        let s = paper_demo_state(false);
        let mut rt = Runtime::new(s, settings_view, (720.0, 688.0), Env::new(false, 2.0));
        rt.frame(0.0);
        assert_eq!(rt.state.settings_tab, SettingsTab::Categories);

        let (x, y) = rt.find("settings/tab/Queues").expect("queues tab");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert_eq!(rt.state.settings_tab, SettingsTab::Queues);

        let (x, y) = rt.find("settings/tab/General").expect("general tab");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        let (x, y) = rt.find("t-dark").expect("dark theme toggle");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert_eq!(rt.state.appearance, ColorScheme::Dark);
    }

    #[test]
    fn menubar_panel_renders_active_items_and_pause_all() {
        let s = paper_demo_state(false);
        let mut rt = Runtime::new(s, menubar_view, (300.0, 266.0), Env::new(false, 2.0));
        rt.frame(0.0);
        assert!(rt.find("menubar/panel").is_some());
        assert!(rt.find(&format!("menubar/item/{}", Uuid::from_u128(1))).is_some());

        let (x, y) = rt.find("menubar/pause-all").expect("pause all button");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(rt.state.paused_all);
    }

    #[test]
    fn sidebar_hides_speed_widget_when_idle() {
        let s = AppState::new_empty();
        let mut rt = Runtime::new(s, main_view, (1440.0, 900.0), Env::new(false, 2.0));
        rt.frame(0.0);
        assert!(rt.find("sidebar/speed").is_none());

        let s_active = paper_demo_state(false);
        let mut rt_active = Runtime::new(s_active, main_view, (1440.0, 900.0), Env::new(false, 2.0));
        rt_active.frame(0.0);
        assert!(rt_active.find("sidebar/speed").is_some());
    }

    #[test]
    fn failure_copy_names_the_cause_and_the_next_step() {
        use crate::ui::drawer::failure_copy;
        assert!(failure_copy("Link expired (HTTP 403)", true).contains("link expired"));
        assert!(failure_copy("HTTP 404 Not Found", false).contains("(404)"));
        assert!(failure_copy("HTTP 503", false).contains("(HTTP 503)"));
        assert!(failure_copy("Connection reset by peer", false).contains("connection dropped"));
        assert!(failure_copy("No space left on device", false).contains("free space"));
        assert!(failure_copy("Join error: task panicked", false).contains("stopped early"));
    }

    #[test]
    fn sidebar_counts_group_thousands() {
        use crate::ui::sidebar::group_digits;
        assert_eq!(group_digits(7), "7");
        assert_eq!(group_digits(999), "999");
        assert_eq!(group_digits(1_284), "1,284");
        assert_eq!(group_digits(1_000_000), "1,000,000");
    }

    #[test]
    fn dragging_panel_edges_resizes_them_within_limits() {
        let mut s = paper_demo_state(false);
        s.drawer_open = true;
        let mut rt = Runtime::new(s, main_view, (1440.0, 900.0), Env::new(false, 2.0));
        rt.frame(0.0);

        let drag = |rt: &mut Runtime<AppState>, key: &str, dx: f32| {
            let (x, y) = rt.find(key).expect("resize handle");
            rt.pointer_down(x, y);
            rt.pointer_move(x + dx / 2.0, y);
            rt.pointer_move(x + dx, y);
            rt.pointer_up(x + dx, y);
            rt.frame(0.0);
        };

        drag(&mut rt, "shell/sidebar-resize", 60.0);
        assert_eq!(rt.state.sidebar_w, 280.0);
        drag(&mut rt, "shell/sidebar-resize", 400.0);
        assert_eq!(rt.state.sidebar_w, crate::ui::SIDEBAR_W.max);

        drag(&mut rt, "drawer/resize", -80.0);
        assert_eq!(rt.state.drawer_w, 400.0);
        drag(&mut rt, "drawer/resize", 400.0);
        assert_eq!(rt.state.drawer_w, crate::ui::DRAWER_W.min);
    }
}
