#![cfg(target_os = "macos")]

use crate::ThemeMode;
use muda::accelerator::{Accelerator, Code, Modifiers};
use muda::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use std::cell::RefCell;

/// An activation coming from the native menu bar.
pub(crate) enum MenuAction {
    About,
    Settings,
    Theme(ThemeMode),
}

struct MenuHandles {
    about: MenuItem,
    settings: MenuItem,
    themes: Vec<(ThemeMode, CheckMenuItem)>,
    // Keep the native menu objects alive: muda's Drop impls remove the
    // items from NSApp's menu bar when the last handle is dropped.
    _menu: Menu,
    _app_menu: Submenu,
    _theme_menu: Submenu,
}

thread_local! {
    static HANDLES: RefCell<Option<MenuHandles>> = const { RefCell::new(None) };
}

/// Builds the native macOS menu bar and installs it on NSApplication.
///
/// Must be called from the main thread after NSApplication exists, i.e. from
/// inside eframe's creator closure.
pub fn install(current: ThemeMode) {
    let about = MenuItem::with_id("menu_about", "About SSHPilot", true, None);
    let settings = MenuItem::with_id(
        "menu_settings",
        "Settings…",
        true,
        Some(Accelerator::new(Modifiers::META, Code::Comma)),
    );
    let theme_items: Vec<CheckMenuItem> = ThemeMode::ALL
        .iter()
        .map(|mode| {
            CheckMenuItem::with_id(
                format!("menu_theme_{}", mode.as_setting()),
                mode.label(),
                true,
                *mode == current,
                None,
            )
        })
        .collect();
    let theme_menu = {
        let item_refs: Vec<&dyn muda::IsMenuItem> = theme_items
            .iter()
            .map(|item| item as &dyn muda::IsMenuItem)
            .collect();
        Submenu::with_items("Theme", true, &item_refs).unwrap()
    };
    let app_menu = Submenu::with_items(
        "SSHPilot",
        true,
        &[
            &about,
            &PredefinedMenuItem::separator(),
            &settings,
            &theme_menu,
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::hide(None),
            &PredefinedMenuItem::hide_others(None),
            &PredefinedMenuItem::show_all(None),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::quit(None),
        ],
    )
    .unwrap();
    let menu = Menu::new();
    menu.append(&app_menu).unwrap();
    menu.init_for_nsapp();
    let themes: Vec<(ThemeMode, CheckMenuItem)> =
        ThemeMode::ALL.iter().copied().zip(theme_items).collect();
    HANDLES.set(Some(MenuHandles {
        about,
        settings,
        themes,
        _menu: menu,
        _app_menu: app_menu,
        _theme_menu: theme_menu,
    }));
}

/// Keeps the Theme submenu checkmarks in sync with the active theme.
pub fn set_theme_checks(current: ThemeMode) {
    HANDLES.with(|handles| {
        if let Some(handles) = handles.borrow().as_ref() {
            for (mode, item) in &handles.themes {
                let _ = item.set_checked(*mode == current);
            }
        }
    });
}

/// Drains pending menu activations, returning the next action or `None`.
pub fn poll_action() -> Option<MenuAction> {
    HANDLES.with(|handles| {
        let handles = handles.borrow();
        let Some(handles) = handles.as_ref() else {
            return None;
        };
        loop {
            match MenuEvent::receiver().try_recv() {
                Ok(event) => {
                    if event.id == *handles.about.id() {
                        return Some(MenuAction::About);
                    }
                    if event.id == *handles.settings.id() {
                        return Some(MenuAction::Settings);
                    }
                    for (mode, item) in &handles.themes {
                        if event.id == *item.id() {
                            return Some(MenuAction::Theme(*mode));
                        }
                    }
                }
                Err(_) => return None,
            }
        }
    })
}
