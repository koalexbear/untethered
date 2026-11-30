//! Raise a window on Wayland with the xdg-activation token of the click that
//! asked for it: Plasma's tray hands one over with a click on the icon, and
//! desktop notifications with a click on them. Without a token a Wayland app
//! can't raise or restore its own window.
use iced::window::{
    Window,
    raw_window_handle::{RawDisplayHandle, RawWindowHandle},
};
use std::{ffi::c_void, ptr::NonNull};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle,
    backend::{Backend, ObjectId},
    delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_registry, wl_surface::WlSurface},
};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;

struct State;
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
delegate_noop!(State: ignore XdgActivationV1);

/// What asking to raise a window came to.
pub(super) enum Raised {
    /// The token went to the compositor, which raises and focuses the window
    /// (and restores it if minimised).
    Sent,
    /// Wayland, but no token: nothing can raise the window.
    Stuck,
    /// Not Wayland: winit's own focus request applies.
    NotWayland,
}

pub(super) fn raise(window: &dyn Window, token: Option<String>) -> Raised {
    let (Ok(display), Ok(surface)) = (window.display_handle(), window.window_handle()) else {
        return Raised::NotWayland;
    };
    let (RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(surface)) =
        (display.as_raw(), surface.as_raw())
    else {
        return Raised::NotWayland;
    };
    let Some(token) = token else {
        return Raised::Stuck;
    };
    // If it doesn't arrive, the window doesn't get the focus, and the caller
    // opens it anew.
    let _ = activate(display.display, surface.surface, token);
    Raised::Sent
}

fn activate(display: NonNull<c_void>, surface: NonNull<c_void>, token: String) -> Option<()> {
    // Iced lends the live display and surface only for this window::run
    // callback. Neither pointer is retained, dispatched by us or destroyed.
    let conn =
        Connection::from_backend(unsafe { Backend::from_foreign_display(display.as_ptr().cast()) });
    let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.as_ptr().cast()) }.ok()?;
    let surface = WlSurface::from_id(&conn, id).ok()?;
    let (globals, queue) = registry_queue_init::<State>(&conn).ok()?;
    let activation = globals.bind::<XdgActivationV1, _, _>(&queue.handle(), 1..=1, ());
    globals.destroy();
    let activation = activation.ok()?;
    activation.activate(token, &surface);
    activation.destroy();
    conn.flush().ok()
}
