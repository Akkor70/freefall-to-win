//! Freefall for Windows, the desktop app.
//!
//! The terminal client (`freefall-windows`) runs one task per launch. This
//! app is what the Mac app's menu bar item is on macOS: an icon in the
//! notification area, a task window opened from it or with a global
//! shortcut (Ctrl+Space by default), a consent dialog before the first
//! frame, and a Stop button next to Esc twice.
//!
//! It runs the very same session as the terminal client
//! (`freefall_windows::run_session`): same backends, same safety rules, same
//! bundled brain. What it adds is UI only.
//!
//! Everything that decides something is OS-neutral and tested on any OS
//! ([`settings`], [`hotkey`], [`task`]). The `win` module only draws the
//! windows and calls the Windows APIs; it is compiled on Windows (checked
//! from any OS with `make check-windows`).

pub mod hotkey;
pub mod keys;
pub mod settings;
pub mod task;

#[cfg(windows)]
mod win;

/// The app's entry point.
pub fn main() -> i32 {
    #[cfg(windows)]
    {
        win::run()
    }
    #[cfg(not(windows))]
    {
        eprintln!("the Freefall desktop app runs on Windows only; try freefall-windows --fake here");
        1
    }
}
