//! The interface the ABI forwards to; implemented by the guest harness for one app type.

use crate::protocol::{
    TickInput, TickOutput, UpdateInput, UpdateOutput, WindowOpened, WindowStyle,
};

/// A hosted app module's backend.
pub trait Backend {
    /// The initial window's host style.
    fn initial_style(&self) -> WindowStyle;
    /// A host window opened; create its guest state.
    fn window_opened(&mut self, input: WindowOpened) -> Result<(), String>;
    /// A host window closed; drop its guest state.
    fn window_closed(&mut self, window: u64);
    /// Ask the app whether `window` may close.
    fn close_requested(&mut self, window: u64) -> bool;
    /// Run `App::update`.
    fn update(&mut self, input: UpdateInput) -> Result<UpdateOutput, String>;
    /// Draw one window and return its requests.
    fn tick(&mut self, input: TickInput) -> Result<TickOutput, String>;
    /// Pixels of the last frame of `window`.
    fn frame(&self, window: u64) -> Option<(&[u8], u32, u32, f32)>;
    /// Serialized accessibility tree of `window`.
    fn accessibility(&mut self, window: u64) -> Result<Vec<u8>, String>;
    /// Apply a serialized accessibility action.
    fn accessibility_action(&mut self, window: u64, request: &[u8]) -> Result<bool, String>;
    /// Save app and window state.
    fn save_state(&mut self) -> Result<Vec<u8>, String>;
}
