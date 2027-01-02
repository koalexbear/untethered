/// The quietest level reported, in dBFS; digital silence reads as this.
pub(super) const QUIET: f32 = -100.0;

/// The microphone's level after processing, for the sensitivity meter.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct InputLevel {
    /// dBFS, from [`QUIET`] to 0, with a meter's fall-back.
    pub db: f32,
    /// The gate hears voice: above the threshold or in its hangover.
    pub voice: bool,
}
impl Default for InputLevel {
    fn default() -> Self {
        Self {
            db: QUIET,
            voice: false,
        }
    }
}
