//! Moves, resizes and closes a window that draws its own frame, see `frame.slint`. Apps include this file.
use slint::winit_030::{EventResult, WinitWindowAccessor, winit::{event::WindowEvent, window::ResizeDirection as R}};

const EDGES: [R; 8] = [R::North, R::South, R::West, R::East, R::NorthWest, R::NorthEast, R::SouthWest, R::SouthEast];

pub fn drag(w: &slint::Window) { w.with_winit_window(|w| w.drag_window()); }
pub fn edge(w: &slint::Window, side: i32) { if let Some(d) = EDGES.get(side as usize) { w.with_winit_window(|w| w.drag_resize_window(*d)); } }
/// Tells `f` whether the window fills the screen, and whether it is the one in use.
pub fn watch(w: &slint::Window, f: impl Fn(Option<bool>, Option<bool>) + 'static) {
    w.on_winit_window_event(move |w, e| {
        match e { WindowEvent::Resized(_) => f(Some(w.is_maximized()), None), WindowEvent::Focused(on) => f(None, Some(*on)), _ => {} }
        EventResult::Propagate
    });
}
/// Connects the `Frame` of a window to all of it.
macro_rules! frame { ($ui:expr) => {{
    use slint::ComponentHandle as _;
    let (ui, f) = (&$ui, $ui.global::<Frame>());
    let with = |does: fn(&slint::Window)| { let w = ui.as_weak(); move || if let Some(u) = w.upgrade() { does(u.window()) } };
    f.on_drag(with(crate::frame::drag));
    // Goes through the same question as any other way of closing, for apps in the middle of something.
    f.on_shut(with(|w| { let _ = w.dispatch_event_with_result(slint::platform::WindowEvent::CloseRequested); }));
    f.on_small(with(|w| w.set_minimized(true)));
    f.on_zoom(with(|w| w.set_maximized(!w.is_maximized())));
    let w = ui.as_weak();
    f.on_edge(move |side| if let Some(u) = w.upgrade() { crate::frame::edge(u.window(), side) });
    let w = ui.as_weak();
    crate::frame::watch(ui.window(), move |full, active| if let Some(u) = w.upgrade() {
        if let Some(v) = full { u.global::<Frame>().set_full(v) }
        if let Some(v) = active { u.global::<Frame>().set_active(v) }
    });
}} }
pub(crate) use frame;
