#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(target_os = "linux")]
pub use linux::set_auto_launch;
#[cfg(target_os = "macos")]
pub use macos::set_auto_launch;
#[cfg(target_os = "windows")]
pub use windows::set_auto_launch;
