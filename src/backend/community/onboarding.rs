//! Onboarding: what the UI waits on while the questions and my answers load.

use super::*;
use crate::api::community::Onboarding;

/// The questions and my picked options of a server; the backend fills each part, the UI reads
/// them every pass.
#[derive(Debug, Default)]
pub struct OnboardingView {
    pub onboarding: Fetch<Onboarding>,
    pub answers: Fetch<Vec<Id>>,
}

pub type OnboardingSlot = Arc<Mutex<OnboardingView>>;

/// The questions alone, for the editor in Server settings (no answers of mine to fetch).
pub type OnboardingEditSlot = Arc<Mutex<Fetch<Onboarding>>>;
