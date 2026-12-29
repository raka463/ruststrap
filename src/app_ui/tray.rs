use super::icons;
use super::{AppWindow, SharedState};
use ruststrap::config::Language;
use ruststrap::i18n::{self, Key};
use slint::Weak;
use std::sync::{Arc, Mutex};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

pub const DEFAULT_TITLE: &str = "ruststrap";

#[derive(Debug, Clone, Default)]
pub struct TrayMenuIds {
    pub open: String,
    pub play: String,
    pub quit: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Open,
    Play,
    Quit,
    None,
}

pub fn classify_tray_action(id: &str, ids: &TrayMenuIds) -> TrayAction {
    if !id.is_empty() && id == ids.open {
        TrayAction::Open
    } else if !id.is_empty() && id == ids.play {
        TrayAction::Play
    } else if !id.is_empty() && id == ids.quit {
        TrayAction::Quit
    } else {
        TrayAction::None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseAction {
    HideToTray,
    Quit,
}

/// Pure close-button decision: once Quit begins, close-to-tray can never hide again.
pub fn close_request_action(close_to_tray: bool, quit_started: bool) -> CloseAction {
    if close_to_tray && !quit_started {
        CloseAction::HideToTray
    } else {
        CloseAction::Quit
    }
}

pub fn build_tray_icon(lang: Language) -> (Option<TrayIcon>, TrayMenuIds) {
    let menu = Menu::new();
    let item_open = MenuItem::new(i18n::t(lang, Key::TrayOpen), true, None);
    let item_play = MenuItem::new(i18n::t(lang, Key::Play), true, None);
    let item_quit = MenuItem::new(i18n::t(lang, Key::TrayQuit), true, None);
    let ids = TrayMenuIds {
        open: item_open.id().0.clone(),
        play: item_play.id().0.clone(),
        quit: item_quit.id().0.clone(),
    };
    let _ = menu.append_items(&[&item_open, &item_play, &item_quit]);

    let tray = icons::app_icon_rgba().and_then(|(rgba, width, height)| {
        let icon = tray_icon::Icon::from_rgba(rgba, width, height).ok()?;
        TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip(DEFAULT_TITLE)
            .with_icon(icon)
            .build()
            .ok()
    });
    (tray, ids)
}

fn schedule_tray_action(weak: &Weak<AppWindow>, action: TrayAction) {
    if action == TrayAction::None {
        return;
    }
    let weak = weak.clone();
    let _ = weak.upgrade_in_event_loop(move |ui| {
        super::handle_tray_action(&ui, action);
    });
}

/// Installs process-wide tray handlers that wake Slint's event loop safely.
pub fn install_tray_handlers(
    weak: Weak<AppWindow>,
    _state: SharedState,
    menu_ids: Arc<Mutex<TrayMenuIds>>,
) {
    let menu_weak = weak.clone();
    let menu_ids_handler = menu_ids.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        let action = menu_ids_handler
            .lock()
            .map(|ids| classify_tray_action(&event.id.0, &ids))
            .unwrap_or(TrayAction::None);
        schedule_tray_action(&menu_weak, action);
    })));

    let tray_weak = weak;
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        let open = matches!(
            event,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } | TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            }
        );
        if open {
            schedule_tray_action(&tray_weak, TrayAction::Open);
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_menu_ids_dispatch_open_play_quit() {
        let ids = TrayMenuIds {
            open: "open-id".into(),
            play: "play-id".into(),
            quit: "quit-id".into(),
        };
        assert_eq!(classify_tray_action("open-id", &ids), TrayAction::Open);
        assert_eq!(classify_tray_action("play-id", &ids), TrayAction::Play);
        assert_eq!(classify_tray_action("quit-id", &ids), TrayAction::Quit);
        assert_eq!(classify_tray_action("unknown-id", &ids), TrayAction::None);
        assert_eq!(classify_tray_action("", &ids), TrayAction::None);
        assert_eq!(classify_tray_action("x", &TrayMenuIds::default()), TrayAction::None);
    }

    #[test]
    fn close_to_tray_rejects_close_until_real_quit() {
        assert_eq!(close_request_action(true, false), CloseAction::HideToTray);
        assert_eq!(close_request_action(true, true), CloseAction::Quit);
        assert_eq!(close_request_action(false, false), CloseAction::Quit);
        assert_eq!(close_request_action(false, true), CloseAction::Quit);
    }
}
