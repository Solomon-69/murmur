//! macOS menu bar dropdown: a real NSPopover, like Ludus and the other menu bar
//! apps. macOS draws the arrow right under the menu bar icon, the pill behind
//! the icon and the spring-in/out animation; the icon gives a small bounce.
//! The panel's content is the `tray_popover` web page, whose WKWebView is moved
//! out of its hidden Tauri window into the popover. It opens on left click,
//! right click and Option-click, and closes on a click elsewhere, a second click
//! on the icon, or a dropdown action. Changing the Dock setting never closes it.

use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Emitter, Manager};

pub const POPOVER_LABEL: &str = "tray_popover";
/// Logical size of the panel. Width is fixed; the page reports its real
/// height through `tray_popover_resize`. Keep in sync with popover.css.
pub const POPOVER_WIDTH: f64 = 288.0;
pub const POPOVER_HEIGHT: f64 = 330.0;

/// Icon bounce on open, same spring as Ludus (scale 1.12 back to 1).
pub const BOUNCE_SCALE: f64 = 1.12;
const BOUNCE_STIFFNESS: f64 = 320.0;
const BOUNCE_DAMPING: f64 = 11.0;

/// Height the page asked for, clamped to a sane range.
pub fn clamp_height(height: f64) -> f64 {
    height.clamp(120.0, 600.0).round()
}

/// Creates the (hidden) Tauri window that owns the dropdown page, and on macOS
/// moves its web view into the popover. Called once at startup so the first
/// click opens instantly.
pub fn prepare(app: &AppHandle) {
    if app.get_webview_window(POPOVER_LABEL).is_some() {
        return;
    }
    let builder = tauri::WebviewWindowBuilder::new(
        app,
        POPOVER_LABEL,
        tauri::WebviewUrl::App("src/popover/index.html".into()),
    )
    .title("murmur")
    .inner_size(POPOVER_WIDTH, POPOVER_HEIGHT)
    .resizable(false)
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .skip_taskbar(true)
    .visible(false)
    .focused(false);
    match builder.build() {
        Ok(w) => {
            #[cfg(target_os = "macos")]
            mac::adopt(app, &w);
            #[cfg(not(target_os = "macos"))]
            let _ = w;
        }
        Err(e) => log::error!("Failed to create the menu bar popover: {e}"),
    }
}

/// Opens the panel under the icon, or closes it when it is already open.
/// `take_keys` is false only for silent test opens (`--show-menu-panel`), so
/// they never take the keyboard from the app in front.
pub fn toggle(app: &AppHandle, take_keys: bool) {
    #[cfg(target_os = "macos")]
    {
        prepare(app);
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || mac::toggle(&handle, take_keys));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, take_keys);
}

/// Opens the panel if it is closed (never closes it).
pub fn open(app: &AppHandle, take_keys: bool) {
    #[cfg(target_os = "macos")]
    {
        prepare(app);
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            if !mac::is_shown() {
                mac::toggle(&handle, take_keys);
            }
        });
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, take_keys);
}

pub fn hide(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    {
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || mac::close(&handle));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

/// After the Dock setting changed: macOS may have moved focus while switching
/// the app between Dock and menu bar only. Keep the open panel open and give
/// it the keyboard back, so the switch stays where it was flipped.
pub fn keep_open_after_policy_change(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    {
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || mac::refocus(&handle));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

/// The page tells us its real height so the panel fits the content exactly.
#[tauri::command]
#[specta::specta]
pub fn tray_popover_resize(app: AppHandle, height: f64) {
    let h = clamp_height(height);
    #[cfg(target_os = "macos")]
    {
        let _ = app.run_on_main_thread(move || mac::set_height(h));
    }
    #[cfg(not(target_os = "macos"))]
    if let Some(w) = app.get_webview_window(POPOVER_LABEL) {
        let _ = w.set_size(tauri::Size::Logical(tauri::LogicalSize {
            width: POPOVER_WIDTH,
            height: h,
        }));
    }
}

/// CATransform3D, laid out as Core Animation expects (m11..m44 row by row).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform3D {
    pub m: [f64; 16],
}

impl Transform3D {
    pub const IDENTITY: Self = Self {
        m: [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ],
    };

    /// Scale by `s` around the point (cx, cy): translate, scale, translate back.
    pub fn scale_about(s: f64, cx: f64, cy: f64) -> Self {
        let mut t = Self::IDENTITY;
        t.m[0] = s;
        t.m[5] = s;
        t.m[12] = cx * (1.0 - s);
        t.m[13] = cy * (1.0 - s);
        t
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use objc2::encode::{Encode, Encoding};
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject, Bool};
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicPtr, Ordering};

    const D: Encoding = Encoding::Double;
    unsafe impl Encode for Transform3D {
        const ENCODING: Encoding = Encoding::Struct("CATransform3D", &[D; 16]);
    }

    // Main-thread-only AppKit objects, kept alive for the app's lifetime.
    static POPOVER: AtomicPtr<AnyObject> = AtomicPtr::new(null_mut());
    static WEBVIEW: AtomicPtr<AnyObject> = AtomicPtr::new(null_mut());
    static MONITOR: AtomicPtr<AnyObject> = AtomicPtr::new(null_mut());
    static BUTTON: AtomicPtr<AnyObject> = AtomicPtr::new(null_mut());

    const NS_RECT_EDGE_MIN_Y: usize = 1;
    const BEHAVIOR_APPLICATION_DEFINED: isize = 0;
    const STYLE_NONACTIVATING_PANEL: usize = 1 << 7;
    const MASK_LEFT_DOWN: u64 = 1 << 1;
    const MASK_RIGHT_DOWN: u64 = 1 << 3;
    const AUTORESIZE_WIDTH_HEIGHT: usize = 18;

    fn cls(name: &std::ffi::CStr) -> Option<&'static AnyClass> {
        AnyClass::get(name)
    }

    /// Moves the page's web view out of its hidden window into a new NSPopover.
    pub fn adopt(app: &AppHandle, window: &tauri::WebviewWindow) {
        let handle = app.clone();
        let res = window.with_webview(move |wv| {
            let webview = wv.inner() as *mut AnyObject;
            // SAFETY: AppKit calls on the main thread (with_webview runs there)
            // with objects that stay alive for the app's lifetime.
            unsafe { build(webview) };
            let _ = handle.emit_to(POPOVER_LABEL, "popover-ready", ());
        });
        if let Err(e) = res {
            log::error!("Menu bar popover: cannot reach the web view: {e}");
        }
    }

    unsafe fn build(webview: *mut AnyObject) {
        if webview.is_null() || !POPOVER.load(Ordering::Acquire).is_null() {
            return;
        }
        let (Some(pop_cls), Some(vc_cls), Some(view_cls)) =
            (cls(c"NSPopover"), cls(c"NSViewController"), cls(c"NSView"))
        else {
            return;
        };
        let size = NSSize::new(POPOVER_WIDTH, POPOVER_HEIGHT);
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), size);
        let container: *mut AnyObject = msg_send![view_cls, alloc];
        let container: *mut AnyObject = msg_send![container, initWithFrame: frame];
        let _: () = msg_send![webview, removeFromSuperview];
        let _: () = msg_send![webview, setFrame: frame];
        let _: () = msg_send![webview, setAutoresizingMask: AUTORESIZE_WIDTH_HEIGHT];
        let _: () = msg_send![container, addSubview: webview];
        let vc: *mut AnyObject = msg_send![vc_cls, alloc];
        let vc: *mut AnyObject = msg_send![vc, init];
        let _: () = msg_send![vc, setView: container];
        let _: () = msg_send![vc, setPreferredContentSize: size];
        let pop: *mut AnyObject = msg_send![pop_cls, alloc];
        let pop: *mut AnyObject = msg_send![pop, init];
        let _: () = msg_send![pop, setContentViewController: vc];
        let _: () = msg_send![pop, setContentSize: size];
        let _: () = msg_send![pop, setBehavior: BEHAVIOR_APPLICATION_DEFINED];
        let _: () = msg_send![pop, setAnimates: true];
        WEBVIEW.store(webview, Ordering::Release);
        POPOVER.store(pop, Ordering::Release);
    }

    pub fn is_shown() -> bool {
        let pop = POPOVER.load(Ordering::Acquire);
        // SAFETY: main thread, live object.
        !pop.is_null() && unsafe { msg_send![pop, isShown] }
    }

    /// The menu bar button of murmur's status item.
    fn status_button(app: &AppHandle) -> *mut AnyObject {
        let Some(tray) = app.try_state::<tauri::tray::TrayIcon>() else {
            return null_mut();
        };
        let ptr = tray
            .with_inner_tray_icon(|inner| {
                let Some(item) = inner.ns_status_item() else {
                    return 0usize;
                };
                let item = objc2::rc::Retained::as_ptr(&item) as *mut AnyObject;
                // SAFETY: main thread (with_inner_tray_icon runs there).
                let button: *mut AnyObject = unsafe { msg_send![item, button] };
                button as usize
            })
            .unwrap_or(0);
        ptr as *mut AnyObject
    }

    pub fn toggle(app: &AppHandle, take_keys: bool) {
        if is_shown() {
            close(app);
            return;
        }
        let pop = POPOVER.load(Ordering::Acquire);
        let button = status_button(app);
        if pop.is_null() || button.is_null() {
            log::warn!("Menu bar popover not ready (popover or icon missing)");
            return;
        }
        BUTTON.store(button, Ordering::Release);
        // SAFETY: main thread; popover, button and web view are live.
        unsafe {
            bounce(button);
            let bounds: NSRect = msg_send![button, bounds];
            let _: () = msg_send![pop, showRelativeToRect: bounds, ofView: button, preferredEdge: NS_RECT_EDGE_MIN_Y];
            let _: () = msg_send![button, highlight: true];
            let _ = app.emit_to(POPOVER_LABEL, "popover-open", ());
            if take_keys {
                take_keyboard();
            }
            start_click_monitor(app);
        }
    }

    /// Lets the panel take key presses (Esc, typing) without activating the
    /// app, so the menu bar and the app in front stay as they were.
    unsafe fn take_keyboard() {
        let webview = WEBVIEW.load(Ordering::Acquire);
        if webview.is_null() {
            return;
        }
        let window: *mut AnyObject = msg_send![webview, window];
        if window.is_null() {
            return;
        }
        let mask: usize = msg_send![window, styleMask];
        if mask & STYLE_NONACTIVATING_PANEL == 0 {
            let _: () = msg_send![window, setStyleMask: mask | STYLE_NONACTIVATING_PANEL];
        }
        let _: () = msg_send![window, makeKeyWindow];
        let _: Bool = msg_send![window, makeFirstResponder: webview];
    }

    /// Closes the panel on any click in another app (like Ludus).
    unsafe fn start_click_monitor(app: &AppHandle) {
        if !MONITOR.load(Ordering::Acquire).is_null() {
            return;
        }
        let Some(event_cls) = cls(c"NSEvent") else {
            return;
        };
        let handle = app.clone();
        let block = block2::RcBlock::new(move |_event: *mut AnyObject| {
            close(&handle);
        });
        let monitor: *mut AnyObject = msg_send![
            event_cls,
            addGlobalMonitorForEventsMatchingMask: MASK_LEFT_DOWN | MASK_RIGHT_DOWN,
            handler: &*block
        ];
        if let Some(kept) = objc2::rc::Retained::retain(monitor) {
            MONITOR.store(objc2::rc::Retained::into_raw(kept), Ordering::Release);
        }
    }

    unsafe fn stop_click_monitor() {
        let monitor = MONITOR.swap(null_mut(), Ordering::AcqRel);
        if monitor.is_null() {
            return;
        }
        if let Some(event_cls) = cls(c"NSEvent") {
            let _: () = msg_send![event_cls, removeMonitor: monitor];
        }
        drop(objc2::rc::Retained::from_raw(monitor));
    }

    pub fn close(app: &AppHandle) {
        // SAFETY: main thread; objects live for the app's lifetime.
        unsafe {
            stop_click_monitor();
            let button = BUTTON.load(Ordering::Acquire);
            if !button.is_null() {
                let _: () = msg_send![button, highlight: false];
            }
            if is_shown() {
                let pop = POPOVER.load(Ordering::Acquire);
                let nil: *mut AnyObject = null_mut();
                let _: () = msg_send![pop, performClose: nil];
                let _ = app.emit_to(POPOVER_LABEL, "popover-close", ());
            }
        }
    }

    pub fn refocus(app: &AppHandle) {
        if !is_shown() {
            return;
        }
        // SAFETY: main thread; live objects.
        unsafe {
            let button = BUTTON.load(Ordering::Acquire);
            if !button.is_null() {
                let _: () = msg_send![button, highlight: true];
            }
            take_keyboard();
            start_click_monitor(app);
        }
    }

    pub fn set_height(h: f64) {
        let pop = POPOVER.load(Ordering::Acquire);
        if pop.is_null() {
            return;
        }
        let size = NSSize::new(POPOVER_WIDTH, h);
        // SAFETY: main thread; live popover.
        unsafe {
            let vc: *mut AnyObject = msg_send![pop, contentViewController];
            if !vc.is_null() {
                let _: () = msg_send![vc, setPreferredContentSize: size];
            }
            let _: () = msg_send![pop, setContentSize: size];
        }
    }

    /// Small spring bounce of the menu bar icon, skipped with Reduce Motion.
    unsafe fn bounce(button: *mut AnyObject) {
        if reduce_motion() {
            return;
        }
        let (Some(anim_cls), Some(value_cls)) = (cls(c"CASpringAnimation"), cls(c"NSValue")) else {
            return;
        };
        let _: () = msg_send![button, setWantsLayer: true];
        let layer: *mut AnyObject = msg_send![button, layer];
        if layer.is_null() {
            return;
        }
        let b: NSRect = msg_send![button, bounds];
        let from = Transform3D::scale_about(
            BOUNCE_SCALE,
            b.origin.x + b.size.width / 2.0,
            b.origin.y + b.size.height / 2.0,
        );
        let key = NSString::from_str("transform");
        let anim: *mut AnyObject = msg_send![anim_cls, animationWithKeyPath: &*key];
        if anim.is_null() {
            return;
        }
        let from_v: *mut AnyObject = msg_send![value_cls, valueWithCATransform3D: from];
        let to_v: *mut AnyObject =
            msg_send![value_cls, valueWithCATransform3D: Transform3D::IDENTITY];
        let _: () = msg_send![anim, setFromValue: from_v];
        let _: () = msg_send![anim, setToValue: to_v];
        let _: () = msg_send![anim, setMass: 1.0f64];
        let _: () = msg_send![anim, setStiffness: BOUNCE_STIFFNESS];
        let _: () = msg_send![anim, setDamping: BOUNCE_DAMPING];
        let settle: f64 = msg_send![anim, settlingDuration];
        let _: () = msg_send![anim, setDuration: settle];
        let name = NSString::from_str("bounce");
        let _: () = msg_send![layer, addAnimation: anim, forKey: &*name];
    }

    unsafe fn reduce_motion() -> bool {
        let Some(ws_cls) = cls(c"NSWorkspace") else {
            return false;
        };
        let ws: *mut AnyObject = msg_send![ws_cls, sharedWorkspace];
        !ws.is_null() && msg_send![ws, accessibilityDisplayShouldReduceMotion]
    }
}

#[derive(Serialize, Type, Clone)]
pub struct PopoverState {
    pub version: String,
    pub busy: bool,
    pub show_in_dock: bool,
    pub update_checks_enabled: bool,
}

#[tauri::command]
#[specta::specta]
pub fn tray_popover_state(app: AppHandle) -> PopoverState {
    let settings = crate::settings::get_settings(&app);
    PopoverState {
        version: app.package_info().version.to_string(),
        busy: crate::tray::dictation_in_progress(&app) || crate::overlay::is_session_showing(),
        show_in_dock: settings.show_in_dock,
        update_checks_enabled: crate::settings::update_checks_effectively_enabled(&settings),
    }
}

/// Runs a dropdown button: the same actions as the native tray menu.
#[tauri::command]
#[specta::specta]
pub fn tray_popover_action(app: AppHandle, action: String) -> Result<(), String> {
    match action.as_str() {
        "cancel" | "settings" | "copy_last_transcript" | "quit" => {
            if action != "cancel" {
                hide(&app);
            }
            crate::handle_tray_menu_action(&app, &action);
            Ok(())
        }
        other => Err(format!("Unknown action '{other}'")),
    }
}

/// "Update App": checks the latest GitHub release of Solomon-69/murmur (the
/// updater feed in tauri.conf.json), downloads and installs it, then restarts.
/// Returns "latest" when this is already the newest version.
#[tauri::command]
#[specta::specta]
pub async fn update_app(app: AppHandle) -> Result<String, String> {
    use tauri_plugin_updater::UpdaterExt;
    let settings = crate::settings::get_settings(&app);
    if !crate::settings::update_checks_effectively_enabled(&settings) {
        return Err("Updates are turned off".to_string());
    }
    let updater = app.updater().map_err(|e| e.to_string())?;
    let Some(update) = updater.check().await.map_err(|e| e.to_string())? else {
        return Ok("latest".to_string());
    };
    let version = update.version.clone();
    let _ = app.emit("update-app-progress", format!("Downloading {version}"));
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|e| e.to_string())?;
    let _ = app.emit("update-app-progress", format!("Installed {version}"));
    app.restart();
}

/// Automatic update check, so the app updates even when only the menu bar
/// icon is open (the main window, which used to run the check, may never
/// open). First check a minute after launch, then every 6 hours. A found
/// update is downloaded and installed; the app restarts into it only while
/// no dictation is running, otherwise the new version starts next launch.
pub fn start_auto_update(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(60));
        loop {
            tauri::async_runtime::block_on(auto_update_once(&app));
            std::thread::sleep(std::time::Duration::from_secs(6 * 60 * 60));
        }
    });
}

async fn auto_update_once(app: &AppHandle) {
    use tauri_plugin_updater::UpdaterExt;
    let settings = crate::settings::get_settings(app);
    if !crate::settings::update_checks_effectively_enabled(&settings) {
        return;
    }
    log::info!("Automatic update check");
    let update = match app.updater() {
        Ok(u) => match u.check().await {
            Ok(Some(update)) => update,
            Ok(None) => return,
            Err(e) => {
                log::warn!("Automatic update check failed: {e}");
                return;
            }
        },
        Err(e) => {
            log::warn!("Updater unavailable: {e}");
            return;
        }
    };
    let version = update.version.clone();
    log::info!("Installing update {version}");
    if let Err(e) = update.download_and_install(|_, _| {}, || {}).await {
        log::warn!("Automatic update {version} failed: {e}");
        return;
    }
    let busy = crate::tray::dictation_in_progress(app) || crate::overlay::is_session_showing();
    if busy {
        log::info!("Update {version} installed; starts at next launch");
    } else {
        log::info!("Update {version} installed; restarting");
        app.restart();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounce_scales_around_the_icon_centre() {
        let t = Transform3D::scale_about(BOUNCE_SCALE, 12.0, 11.0);
        // The centre stays put: (12, 11) maps to itself.
        let x = 12.0 * t.m[0] + t.m[12];
        let y = 11.0 * t.m[5] + t.m[13];
        assert!((x - 12.0).abs() < 1e-9 && (y - 11.0).abs() < 1e-9);
        assert_eq!(
            Transform3D::scale_about(1.0, 5.0, 5.0),
            Transform3D::IDENTITY
        );
    }

    #[test]
    fn panel_height_is_clamped() {
        assert_eq!(clamp_height(50.0), 120.0);
        assert_eq!(clamp_height(330.4), 330.0);
        assert_eq!(clamp_height(9000.0), 600.0);
    }
}
