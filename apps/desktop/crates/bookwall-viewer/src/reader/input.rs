//! Keyboard actions and pointer gestures of the reader.

use std::cell::Cell;
use std::rc::Rc;

use bookwall_core::reader::{ClickZone, ReaderAction, Side, StepSize};
use relm4::adw::prelude::*;
use relm4::gtk::{self, gdk, gio, glib};
use relm4::{ComponentSender, adw};

use super::page_view::PageView;
use super::window::{ReaderInput, ReaderWindow, SettingKind};
use crate::app::close_window;

/// Zoom change of one wheel notch or key press.
const ZOOM_STEP: f32 = 1.25;
/// Pointer travel, in pixels, after which a press is a drag and not a click.
const DRAG_THRESHOLD: f64 = 4.0;
/// Pixels of a touchpad scroll that count as one wheel notch.
const SURFACE_PER_NOTCH: f64 = 50.0;
/// Most pages one scroll event turns, whatever it claims.
const MAX_NOTCHES: f64 = 10.0;

/// Window actions that work for every kind of book.
pub(super) fn install_window_actions(
    window: &adw::ApplicationWindow,
    sender: &ComponentSender<ReaderWindow>,
) {
    window.add_action_entries([
        action(sender, "toggle-fullscreen", || {
            ReaderInput::ToggleFullscreen
        }),
        action(sender, "toggle-menu", || ReaderInput::ToggleMenu),
        action(sender, "show-toc", || ReaderInput::ToggleToc),
        action(sender, "copy-selection", || ReaderInput::CopySelection),
        action(sender, "escape", || ReaderInput::Escape),
        gio::ActionEntry::builder("close-reader")
            .activate(|window: &adw::ApplicationWindow, _, _| {
                let window = window.clone();
                glib::idle_add_local_once(move || close_window(&window));
            })
            .build(),
    ]);
}

/// Window actions for books that are read page by page.
pub(super) fn install_page_actions(
    window: &adw::ApplicationWindow,
    sender: &ComponentSender<ReaderWindow>,
) {
    use ReaderInput::{Perform, Side as ToSide, Zoom};
    window.add_action_entries([
        action(sender, "next-page", || Perform(ReaderAction::Next)),
        action(sender, "previous-page", || Perform(ReaderAction::Previous)),
        action(sender, "first-page", || Perform(ReaderAction::First)),
        action(sender, "last-page", || Perform(ReaderAction::Last)),
        action(sender, "go-left", || ToSide(Side::Left, StepSize::Slot)),
        action(sender, "go-right", || ToSide(Side::Right, StepSize::Slot)),
        action(sender, "go-left-single", || {
            ToSide(Side::Left, StepSize::Single)
        }),
        action(sender, "go-right-single", || {
            ToSide(Side::Right, StepSize::Single)
        }),
        action(sender, "go-left-continuous", || {
            ToSide(Side::Left, StepSize::Continuous)
        }),
        action(sender, "go-right-continuous", || {
            ToSide(Side::Right, StepSize::Continuous)
        }),
        action(sender, "zoom-in", || Zoom {
            factor: ZOOM_STEP,
            anchor: None,
        }),
        action(sender, "zoom-out", || Zoom {
            factor: 1.0 / ZOOM_STEP,
            anchor: None,
        }),
        action(sender, "zoom-reset", || ReaderInput::ZoomReset),
        action(sender, "nudge-offset", || ReaderInput::NudgeOffset),
        action(sender, "show-thumbnails", || ReaderInput::ToggleThumbnails),
        action(sender, "cycle-direction", || {
            ReaderInput::CycleSetting(SettingKind::Direction)
        }),
        action(sender, "toggle-spread", || ReaderInput::ToggleSpread),
        action(sender, "cycle-spread-mode", || {
            ReaderInput::CycleSetting(SettingKind::SpreadMode)
        }),
        action(sender, "cycle-fit-mode", || {
            ReaderInput::CycleSetting(SettingKind::FitMode)
        }),
    ]);
}

fn action(
    sender: &ComponentSender<ReaderWindow>,
    name: &'static str,
    input: fn() -> ReaderInput,
) -> gio::ActionEntry<adw::ApplicationWindow> {
    let sender = sender.clone();
    gio::ActionEntry::builder(name)
        .activate(move |_: &adw::ApplicationWindow, _, _| sender.input(input()))
        .build()
}

/// Clicks in the thirds of the page, dragging to select text or to pan,
/// dragging with the middle button to pan, the wheel to turn pages and
/// Ctrl+wheel to zoom at the pointer.
pub(super) fn install_pointer_input(page_view: &PageView, sender: &ComponentSender<ReaderWindow>) {
    page_view.connect_resized({
        let sender = sender.clone();
        move |width, height| sender.input(ReaderInput::ViewportResized(width, height))
    });

    let dragged = install_drag(page_view, sender);

    install_pan(page_view, sender);

    let click = gtk::GestureClick::new();
    click.connect_released({
        let sender = sender.clone();
        move |gesture, _, x, _| {
            if dragged.get() {
                return;
            }
            if let Some(widget) = gesture.widget() {
                let zone = ClickZone::at(x, f64::from(widget.width()));
                sender.input(ReaderInput::Click(zone));
            }
        }
    });
    page_view.add_controller(click);

    install_wheel(page_view, sender);
}

/// Dragging selects text or pans. Returns whether the pointer was dragged since it was pressed.
fn install_drag(page_view: &PageView, sender: &ComponentSender<ReaderWindow>) -> Rc<Cell<bool>> {
    let dragged = Rc::new(Cell::new(false));
    let drag = gtk::GestureDrag::new();
    let last_offset = Rc::new(Cell::new((0.0, 0.0)));
    let start = Rc::new(Cell::new((0.0, 0.0)));
    drag.connect_drag_begin({
        let (dragged, last_offset, start) = (dragged.clone(), last_offset.clone(), start.clone());
        move |_, x, y| {
            dragged.set(false);
            last_offset.set((0.0, 0.0));
            start.set((x, y));
        }
    });
    drag.connect_drag_update({
        let (sender, dragged) = (sender.clone(), dragged.clone());
        move |_, x, y| {
            if !dragged.get() && x.hypot(y) < DRAG_THRESHOLD {
                return;
            }
            dragged.set(true);
            let (last_x, last_y) = last_offset.replace((x, y));
            let (start_x, start_y) = start.get();
            sender.input(ReaderInput::Drag {
                from: (start_x as f32, start_y as f32),
                to: ((start_x + x) as f32, (start_y + y) as f32),
                dx: (x - last_x) as f32,
                dy: (y - last_y) as f32,
            });
        }
    });
    page_view.add_controller(drag);
    dragged
}

/// Dragging with the middle button pans.
fn install_pan(page_view: &PageView, sender: &ComponentSender<ReaderWindow>) {
    let pan = gtk::GestureDrag::builder()
        .button(gdk::BUTTON_MIDDLE)
        .build();
    let panned = Rc::new(Cell::new((0.0, 0.0)));
    pan.connect_drag_begin({
        let panned = panned.clone();
        move |_, _, _| panned.set((0.0, 0.0))
    });
    pan.connect_drag_update({
        let sender = sender.clone();
        move |_, x, y| {
            let (last_x, last_y) = panned.replace((x, y));
            sender.input(ReaderInput::Pan {
                dx: (x - last_x) as f32,
                dy: (y - last_y) as f32,
            });
        }
    });
    page_view.add_controller(pan);
}

/// The wheel turns pages, and zooms at the pointer with Ctrl.
fn install_wheel(page_view: &PageView, sender: &ComponentSender<ReaderWindow>) {
    let pointer = Rc::new(Cell::new(None));
    let motion = gtk::EventControllerMotion::new();
    motion.connect_motion({
        let pointer = pointer.clone();
        move |_, x, y| pointer.set(Some((x as f32, y as f32)))
    });
    motion.connect_leave({
        let pointer = pointer.clone();
        move |_| pointer.set(None)
    });
    page_view.add_controller(motion);

    // Touchpads report fractions of a notch, or pixels; a page turns once
    // they add up to one notch.
    let scrolled = Cell::new(0.0);
    let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    scroll.connect_scroll({
        let sender = sender.clone();
        move |controller, _, dy| {
            if !dy.is_finite() {
                return glib::Propagation::Stop;
            }
            let dy = if controller.unit() == gdk::ScrollUnit::Surface {
                dy / SURFACE_PER_NOTCH
            } else {
                dy
            };
            let zooming = controller
                .current_event_state()
                .contains(gdk::ModifierType::CONTROL_MASK);
            if zooming {
                sender.input(ReaderInput::Zoom {
                    factor: ZOOM_STEP.powf(-dy as f32),
                    anchor: pointer.get(),
                });
                return glib::Propagation::Stop;
            }
            let total: f64 = scrolled.get() + dy;
            let notches = total.trunc().clamp(-MAX_NOTCHES, MAX_NOTCHES);
            scrolled.set(total.fract());
            let turn = if notches > 0.0 {
                ReaderAction::Next
            } else {
                ReaderAction::Previous
            };
            for _ in 0..notches.abs() as u32 {
                sender.input(ReaderInput::Perform(turn));
            }
            glib::Propagation::Stop
        }
    });
    page_view.add_controller(scroll);
}
