// A release build gets no console window on Windows; numbers come from the
// settings window, and errors are shown in a message box (see panic_box).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::rc::Rc;

use gpui::{
    App, AppContext as _, Bounds, DisplayId, Entity, Global, KeyBinding, PlatformDisplay,
    TitlebarOptions, WindowBounds, WindowHandle, WindowOptions, actions, point, px, size,
};
use gpui_ce_elements::editable_text::actions::{DEFAULT_INPUT_CONTEXT, default_bindings};

mod color_wheel;
mod control;
mod display;
mod panic_box;
mod settings;
mod ui;

use control::ControlPanel;
use display::StatusDisplay;
use settings::AppSettings;

// Global Actions the application handles
actions!([Quit]);

/// The keystroke (OS-dependent) for quitting the application
const QUIT_KEYSTROKE: &str = cfg_select! {
    target_os = "macos" => "cmd-q",
    _ => "alt-f4"
};

/// The two windows and what they share. The settings window owns the
/// application: closing it quits, number display included. The number
/// display window has no title bar on Windows; it is opened, and replaced
/// when it moves to another display, from the settings window.
struct Windows {
    settings: Entity<AppSettings>,
    display: Entity<StatusDisplay>,
    /// The window showing `display`, if open
    display_window: Option<WindowHandle<StatusDisplay>>,
    control: Option<WindowHandle<ControlPanel>>,
}

impl Global for Windows {}

/// Opens the settings window. It is an ordinary window, so it can live on
/// another display than the number display.
fn open_control_window(cx: &mut App) {
    let windows = cx.global::<Windows>();
    let (settings, display) = (windows.settings.clone(), windows.display.downgrade());
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(720.), px(860.)),
            cx,
        ))),
        titlebar: Some(TitlebarOptions {
            title: Some("Nummernanzeige – Einstellungen".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    let handle = cx
        .open_window(options, |window, cx| {
            cx.new(|cx| ControlPanel::new(settings, display, window, cx))
        })
        .ok();
    cx.global_mut::<Windows>().control = handle;
}

/// Window options for the number display filling `display` (the usable
/// part of it, without taskbar or menu bar).
fn display_window_options(display: Option<Rc<dyn PlatformDisplay>>) -> WindowOptions {
    let (display_id, bounds) = match display {
        Some(display) => {
            let visible = display.visible_bounds();
            // macOS places windows relative to their display, Windows in
            // desktop coordinates.
            let origin = if cfg!(target_os = "macos") {
                let full = display.bounds();
                point(
                    visible.origin.x - full.origin.x,
                    visible.origin.y - full.origin.y,
                )
            } else {
                visible.origin
            };
            (Some(display.id()), Bounds::new(origin, visible.size))
        }
        None => (None, Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(720.)))),
    };
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id,
        titlebar: Some(TitlebarOptions {
            title: Some("Nummernanzeige".into()),
            appears_transparent: true,
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// The display with the UUID `uuid` (as saved in the settings), if it is
/// connected.
fn find_display_by_uuid(uuid: &str, cx: &App) -> Option<Rc<dyn PlatformDisplay>> {
    cx.displays()
        .into_iter()
        .find(|display| display.uuid().is_ok_and(|id| id.to_string() == uuid))
}

/// The display the number display is on now.
pub(crate) fn current_display(cx: &mut App) -> Option<DisplayId> {
    let handle = cx.try_global::<Windows>()?.display_window?;
    handle
        .update(cx, |_, window, cx| window.display(cx).map(|display| display.id()))
        .ok()
        .flatten()
}

/// Shows the number display on `display_id` and remembers the choice: opens
/// it there, or moves it there if it is open elsewhere. There is no way to
/// move a window to another display directly, so a new window with the same
/// content replaces the old one.
pub(crate) fn move_display_window(display_id: DisplayId, cx: &mut App) {
    if current_display(cx) == Some(display_id) {
        return;
    }
    let Some(display) = cx.find_display(display_id) else {
        return;
    };
    let uuid = display.uuid().ok().map(|uuid| uuid.to_string());
    let windows = cx.global::<Windows>();
    let (entity, old_window, settings) = (
        windows.display.clone(),
        windows.display_window,
        windows.settings.clone(),
    );
    let options = WindowOptions {
        // The settings window, where the click came from, stays in front.
        focus: false,
        ..display_window_options(Some(display))
    };
    let Ok(new_window) = cx.open_window(options, move |_, _| entity) else {
        return;
    };
    cx.global_mut::<Windows>().display_window = Some(new_window);
    if let Some(old_window) = old_window {
        let _ = old_window.update(cx, |_, window, _| window.remove_window());
    }

    settings.update(cx, |settings, cx| {
        settings.display = uuid;
        let _ = settings.save();
        cx.notify();
    });
    if let Some(control) = cx.global::<Windows>().control {
        let _ = control.update(cx, |_, window, _| window.activate());
    }
}

/// Sets up fonts, key bindings and both windows: the number display, filling
/// the chosen display, and the settings window in front of it. Closing the
/// number display quits the application, settings window included.
fn app_did_finish_launching(cx: &mut App) {
    cx.text_system()
        .add_fonts(vec![std::borrow::Cow::Borrowed(settings::UI_FONT)])
        .unwrap();
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.bind_keys([KeyBinding::new(QUIT_KEYSTROKE, Quit, None)]);
    cx.bind_keys(default_bindings().as_keybindings(Some(DEFAULT_INPUT_CONTEXT)));

    let settings = cx.new(|_| AppSettings::load());

    // The display chosen last time, if it is still connected.
    let display = settings
        .read(cx)
        .display
        .clone()
        .and_then(|uuid| find_display_by_uuid(&uuid, cx))
        .or_else(|| cx.primary_display());
    let display_settings = settings.clone();
    let display_window = cx
        .open_window(display_window_options(display), |_, cx| {
            cx.new(|cx| StatusDisplay::new(display_settings, cx))
        })
        .unwrap();
    let display = display_window
        .entity(cx)
        .expect("the display window was just opened");

    cx.set_global(Windows {
        settings,
        display,
        display_window: Some(display_window),
        control: None,
    });
    open_control_window(cx);

    // The settings window owns the application. A closed number display
    // can be opened again from it.
    cx.on_window_closed(|cx, closed| {
        let windows = cx.global_mut::<Windows>();
        if windows.control.is_some_and(|control| control.window_id() == closed) {
            cx.quit();
        } else if windows
            .display_window
            .is_some_and(|window| window.window_id() == closed)
        {
            windows.display_window = None;
            if let Some(control) = windows.control {
                let _ = control.update(cx, |_, _, cx| cx.notify());
            }
        }
    })
    .detach();
    cx.activate(true);
}

/// The main function. Sets up the GPUI application and runs it.
fn main() {
    panic_box::install();
    gpui_platform::application().run(app_did_finish_launching);
}
