//! Clips for the menus. The project's owner chooses an MP4 (H.264, as YouTube
//! Studio, phones and editors write it); [`shrink`] makes a small silent one
//! of a stretch of it, in a container of our own ([`Clip`]), and [`Player`]
//! shows it over and over. The same decoder runs everywhere, so a clip that
//! plays on the owner's device plays on all.

mod clip;
mod play;
mod shrink;

pub use clip::Clip;
pub use play::Player;
pub use shrink::{Info, Take, probe, shrink};

/// A clip fits in this, upright or not.
pub const MAX: [u32; 2] = [960, 540];
/// The longest there is.
pub const LONGEST: u32 = 180;
