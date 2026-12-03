//! The template Add a server previews: asked for on the user's Continue click, one at a time.
//! A click on another code replaces the entry; the dialog's closing forgets it.

use crate::backend::AccountEvent;
use crate::model::TemplatePreview;

#[derive(Debug)]
pub struct TemplateEntry {
    pub code: String,
    pub loading: bool,
    /// None until Discord answers.
    pub result: Option<Result<TemplatePreview, String>>,
}

impl super::AccountState {
    /// Whether to send `ResolveTemplate` for `code` now: it is not loading and has no answer
    /// yet (a failed one is asked again on the next click). Replaces another code's entry.
    pub fn request_template(&mut self, code: &str) -> bool {
        match &self.template {
            Some(t) if t.code == code && (t.loading || matches!(t.result, Some(Ok(_)))) => false,
            _ => {
                self.template = Some(TemplateEntry { code: code.to_owned(), loading: true, result: None });
                true
            }
        }
    }

    /// The entry for `code`, if it is the one shown.
    pub fn template_for(&self, code: &str) -> Option<&TemplateEntry> {
        self.template.as_ref().filter(|t| t.code == code)
    }

    pub(super) fn template_answer(&mut self, ev: AccountEvent) {
        if let AccountEvent::TemplateResolved { code, result } = ev
            && let Some(t) = self.template.as_mut().filter(|t| t.code == code)
        {
            (t.loading, t.result) = (false, Some(result));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::account::AccountState;

    #[test]
    fn one_template_is_asked_for_per_click_and_a_late_answer_is_dropped() {
        let mut a = AccountState::default();
        assert!(a.request_template("abc"));
        assert!(!a.request_template("abc"), "still loading");
        assert!(a.request_template("xyz"), "another code replaces it");
        a.template_answer(AccountEvent::TemplateResolved { code: "abc".into(), result: Ok(TemplatePreview::default()) });
        assert!(a.template_for("xyz").is_some_and(|t| t.loading), "the old answer is dropped");
        a.template_answer(AccountEvent::TemplateResolved { code: "xyz".into(), result: Err("gone".into()) });
        assert!(a.request_template("xyz"), "a failed one is asked again by the next click");
        a.template_answer(AccountEvent::TemplateResolved { code: "xyz".into(), result: Ok(TemplatePreview::default()) });
        assert!(!a.request_template("xyz"), "an answered one is kept");
    }
}
