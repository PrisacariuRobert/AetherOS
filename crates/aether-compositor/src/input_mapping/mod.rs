use aether_protocol::GestureEvent;

use crate::window_management::actions::ShellAction;

#[derive(Default)]
pub struct GestureMapper;

impl GestureMapper {
    pub fn map_event(&self, event: &GestureEvent) -> Option<ShellAction> {
        match event {
            GestureEvent::CursorMove(move_evt) => Some(ShellAction::UpdateCursor {
                x: move_evt.x,
                y: move_evt.y,
                z: move_evt.z,
                confidence: move_evt.confidence,
            }),
            GestureEvent::PinchStart(evt) => Some(ShellAction::MouseDown { hand: evt.hand }),
            GestureEvent::PinchEnd(evt) => Some(ShellAction::MouseUp { hand: evt.hand }),
            GestureEvent::TwoHandScale(evt) => Some(ShellAction::ScaleFocusedWindow {
                delta: evt.scale_delta,
            }),
            GestureEvent::OpenPalm => Some(ShellAction::GoHome),
        }
    }
}
