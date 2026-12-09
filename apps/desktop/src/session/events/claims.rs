//! Once-per-event claims: each window decides whether it takes what an event calls
//! for (a notification, a sound) exactly once.


/// Whether a window already took what an event calls for once (a notification, a sound). Each
/// window with the session's tab decides; the first to decide yes takes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Claim {
    #[default]
    Open,
    Taken,
}

impl Claim {
    /// `want`: this window would post it. The next state, and whether this window does.
    pub fn step(self, want: bool) -> (Claim, bool) {
        match (self, want) {
            (Claim::Open, true) => (Claim::Taken, true),
            (state, _) => (state, false),
        }
    }
}
