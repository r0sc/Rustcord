//! A masked link (`[label](https://…)`) shows a text that is not its address, so a click asks
//! first (extra-001): the real address and its domain in a dialog, "Open link" or Cancel, and
//! "Trust this domain" to skip the question for links to that domain from then on
//! (`Settings::trusted_domains`, on this device only). Plain links show their address and
//! open at once, as before. Nothing is fetched or sent: the dialog only decides whether the
//! browser is opened.
//!
//! shortcut: no list of known-bad domains (Discord's lives on its CDN, its address is not
//! verified); a link whose address hides its host behind a username or uses punycode letters
//! gets a warning line instead.

use crate::config::MAX_TRUSTED_DOMAINS;
use crate::ui::UiCx;
use egui::RichText;

/// The domain a link goes to: the host in lower case without a leading `www.` (None for
/// anything that is not an http(s) link with a host).
pub(super) fn domain_of(url: &str) -> Option<String> {
    let u = reqwest::Url::parse(url).ok().filter(|u| matches!(u.scheme(), "http" | "https"))?;
    let host = u.host_str()?.trim_end_matches('.').to_lowercase();
    Some(host.strip_prefix("www.").map_or(host.clone(), str::to_owned)).filter(|h| !h.is_empty())
}

/// Whether the user trusts the domain of `url` (a masked link to it opens without asking).
pub(in crate::ui) fn trusted(list: &[String], url: &str) -> bool {
    domain_of(url).is_some_and(|d| list.contains(&d))
}

/// Adds `domain` to the trusted ones (at most `MAX_TRUSTED_DOMAINS`, the oldest go first).
pub(super) fn trust(list: &mut Vec<String>, domain: &str) {
    if domain.is_empty() || list.iter().any(|d| d == domain) {
        return;
    }
    list.push(domain.to_owned());
    if list.len() > MAX_TRUSTED_DOMAINS {
        list.remove(0);
    }
}

/// What looks wrong with the address, if anything: a username before the host (`a.com@evil.com`
/// opens evil.com) or a host written with punycode letters (look-alike characters).
pub(super) fn warning(url: &str) -> Option<&'static str> {
    let u = reqwest::Url::parse(url).ok()?;
    if !u.username().is_empty() || u.password().is_some() {
        Some("This address has a name in front of the domain. It can make a link look like another site.")
    } else if u.host_str().is_some_and(|h| h.split('.').any(|l| l.starts_with("xn--"))) {
        Some("This domain uses letters that can look like other ones. Check it carefully.")
    } else {
        None
    }
}

fn pending_id() -> egui::Id {
    egui::Id::unique("rc_link_guard")
}

/// What a dialog pass drew last (the pass number), so many links on screen draw it once.
fn drawn_id() -> egui::Id {
    egui::Id::unique("rc_link_guard_drawn")
}

/// A question asked or drawn in pass `last` is still wanted in pass `pass` when no pass went by in between.
fn still_pending(last: Option<u64>, pass: u64) -> bool {
    last.is_some_and(|l| l + 1 >= pass)
}

/// The question that is pending: the address and whether "Trust" is ticked.
fn set(ctx: &egui::Context, q: Option<(String, bool)>) {
    ctx.data_mut(|d| d.insert_temp::<Option<(String, bool)>>(pending_id(), q));
}

/// A masked link was clicked: ask about it.
pub(in crate::ui) fn ask(ctx: &egui::Context, url: &str) {
    set(ctx, Some((url.to_owned(), false)));
    // Read outside `data_mut`: the context is locked inside it, so reading it there deadlocks.
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(drawn_id(), pass));
    ctx.request_repaint();
}

/// Draws the question while one is pending (called by every link; draws once per pass).
pub(in crate::ui) fn dialog(ctx: &egui::Context, cx: &mut UiCx<'_>) {
    let Some((url, mut trust_it)) = ctx.data(|d| d.get_temp::<Option<(String, bool)>>(pending_id())).flatten() else { return };
    let pass = ctx.cumulative_pass_nr();
    let last = ctx.data(|d| d.get_temp::<u64>(drawn_id()));
    if last == Some(pass) {
        return;
    }
    // Only links draw the question: a pass without one (another channel, a closed page) drops it.
    if !still_pending(last, pass) {
        set(ctx, None);
        return;
    }
    ctx.data_mut(|d| d.insert_temp(drawn_id(), pass));
    let domain = domain_of(&url).unwrap_or_default();
    let theme = cx.theme.clone();
    let pal = crate::ui::messages::Pal::new(&theme);
    let resp = crate::ui::dialog(ctx, &theme, "rc_link_guard_dialog", 440.0, "Open this link?", |ui| {
        crate::ui::dialog_text(ui, &theme, "This link leads to another website. Only open it if you trust where it goes.");
        ui.add_space(4.0);
        ui.label(RichText::new(&domain).font(crate::ui::semibold(pal.title())).color(pal.text));
        // The whole address, selectable, so the person can read all of it.
        ui.add(egui::Label::new(RichText::new(truncated(&url)).color(pal.muted).size(pal.meta())).wrap().selectable(true));
        if let Some(w) = warning(&url) {
            ui.add_space(4.0);
            ui.label(RichText::new(w).color(theme.colors.danger.to_color32()).size(pal.meta()));
        }
        ui.add_space(4.0);
        crate::ui::server_menu::check_row(ui, &pal, &format!("Trust {domain}"), &mut trust_it, true);
        crate::ui::dialog_buttons(ui, &theme, "Open link", false, !domain.is_empty())
    });
    match resp.inner {
        Some(true) => {
            if trust_it {
                trust(&mut cx.settings.trusted_domains, &domain);
                if let Err(e) = cx.settings.save() {
                    cx.view.toast(format!("Could not save settings: {e}"), true);
                }
            }
            set(ctx, None);
            ctx.open_url(egui::OpenUrl::new_tab(&url));
        }
        Some(false) => set(ctx, None),
        None if resp.should_close() => set(ctx, None),
        // The checkbox is the only thing that changes while the question stays.
        None => set(ctx, Some((url, trust_it))),
    }
}

/// An address cut at 400 characters with an ellipsis (a dialog must not fill the screen).
fn truncated(url: &str) -> String {
    if url.chars().count() <= 400 {
        return url.to_owned();
    }
    url.chars().take(399).chain(['…']).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_domain_is_the_host_without_www() {
        assert_eq!(domain_of("https://www.Rust-Lang.org/learn?x=1").as_deref(), Some("rust-lang.org"));
        assert_eq!(domain_of("http://docs.rs:8080/x").as_deref(), Some("docs.rs"));
        assert_eq!(domain_of("https://a.com@evil.example/x").as_deref(), Some("evil.example"), "the host, not the name before it");
        assert_eq!(domain_of("ftp://x.org/"), None);
        assert_eq!(domain_of("file:///etc/passwd"), None);
        assert_eq!(domain_of("not a url"), None);
    }

    #[test]
    fn trusted_domains_match_by_domain_only() {
        let list = vec!["rust-lang.org".to_owned()];
        assert!(trusted(&list, "https://www.rust-lang.org/book"));
        assert!(!trusted(&list, "https://blog.rust-lang.org/"), "a subdomain is another domain");
        assert!(!trusted(&list, "https://rust-lang.org.evil.example/"));
        assert!(!trusted(&list, "https://x.org/?u=rust-lang.org"));
        assert!(!trusted(&[], "https://rust-lang.org/"));
    }

    #[test]
    fn the_list_is_bounded_and_has_no_doubles() {
        let mut list = Vec::new();
        trust(&mut list, "a.org");
        trust(&mut list, "a.org");
        trust(&mut list, "");
        assert_eq!(list, ["a.org"]);
        for i in 0..MAX_TRUSTED_DOMAINS + 5 {
            trust(&mut list, &format!("d{i}.org"));
        }
        assert_eq!(list.len(), MAX_TRUSTED_DOMAINS);
        assert!(!list.contains(&"a.org".to_owned()), "the oldest went first");
    }

    #[test]
    fn a_question_nobody_drew_is_dropped() {
        assert!(still_pending(Some(5), 5));
        assert!(still_pending(Some(5), 6));
        assert!(!still_pending(Some(5), 7), "a pass without a link went by");
        assert!(!still_pending(None, 7));
    }

    #[test]
    fn disguised_addresses_get_a_warning() {
        assert!(warning("https://google.com@evil.example/").is_some());
        assert!(warning("https://xn--pple-43d.com/").is_some());
        assert!(warning("https://rust-lang.org/").is_none());
        assert_eq!(truncated(&"a".repeat(500)).chars().count(), 400);
    }
}
