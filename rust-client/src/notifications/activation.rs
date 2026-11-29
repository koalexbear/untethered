//! Present the main surface using the token Plasma supplied for this click.
use iced::window::{
    Window,
    raw_window_handle::{RawDisplayHandle, RawWindowHandle},
};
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

pub(super) fn activate(window: &dyn Window, token: String) -> bool {
    let (Ok(display), Ok(surface)) = (window.display_handle(), window.window_handle()) else {
        return false;
    };
    let (RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(surface)) =
        (display.as_raw(), surface.as_raw())
    else {
        return false;
    };
    // Iced lends the live display and surface only for this window::run
    // callback. Neither pointer is retained, dispatched by us or destroyed.
    let conn = Connection::from_backend(unsafe {
        Backend::from_foreign_display(display.display.as_ptr().cast())
    });
    let Ok(id) =
        (unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.surface.as_ptr().cast()) })
    else {
        return false;
    };
    let Ok(surface) = WlSurface::from_id(&conn, id) else {
        return false;
    };
    let Ok((globals, queue)) = registry_queue_init::<State>(&conn) else {
        return false;
    };
    let activation = globals.bind::<XdgActivationV1, _, _>(&queue.handle(), 1..=1, ());
    globals.destroy();
    let Ok(activation) = activation else {
        return false;
    };
    activation.activate(token, &surface);
    activation.destroy();
    conn.flush().is_ok()
}
