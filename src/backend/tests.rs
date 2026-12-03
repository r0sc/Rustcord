use super::*;
use super::chat::TypingThrottle;

#[test]
fn a_captcha_answer_goes_into_the_parked_request() {
    let answer = || CaptchaChallenge { sitekey: "k".into(), rqdata: None, rqtoken: Some("rq".into()), session_id: None }.answer(Secret::new("tok".into()));
    let has = |c: &Option<CaptchaAnswer>| c.as_ref().is_some_and(|a| a.key.expose() == "tok" && a.rqtoken.as_deref() == Some("rq"));
    let keys = Arc::new(RaKeys::generate().unwrap());
    let mut cmds = vec![
        Command::LoginPassword { login: "a".into(), password: Secret::new("p".into()), remember: true, captcha: None },
        Command::ForgotPassword { login: "a@b.c".into(), captcha: None },
        Command::SubmitMfa { method: MfaMethod::Totp, code: Secret::new("1".into()), captcha: None },
        Command::SendMfaSms { captcha: None },
        Command::QrExchange { ticket: Secret::new("t".into()), keys, remember: false, captcha: None },
    ];
    for c in &mut cmds {
        set_answer(c, answer());
        assert!(
            match c {
                Command::LoginPassword { captcha, .. }
                | Command::ForgotPassword { captcha, .. }
                | Command::SubmitMfa { captcha, .. }
                | Command::SendMfaSms { captcha }
                | Command::QrExchange { captcha, .. } => has(captcha),
                _ => false,
            },
            "{c:?}"
        );
    }
    // Anything else is left alone.
    let mut logout = Command::Logout { user: None, revoke: true };
    set_answer(&mut logout, answer());
    assert!(matches!(logout, Command::Logout { .. }));
}

#[test]
fn typing_throttle_per_channel_and_reset() {
    let mut t = TypingThrottle::default();
    let t0 = Instant::now();
    assert!(t.should_send(Id(1), t0));
    assert!(!t.should_send(Id(1), t0 + Duration::from_secs(7)));
    assert!(t.should_send(Id(2), t0), "other channels have their own window");
    assert!(t.should_send(Id(1), t0 + TYPING_RESEND));
    t.reset(Id(1));
    assert!(t.should_send(Id(1), t0 + TYPING_RESEND), "a sent message resets the throttle");
    assert!(!t.should_send(Id(1), t0 + TYPING_RESEND + Duration::from_secs(1)));
    // Old entries are dropped on the way.
    assert!(t.should_send(Id(3), t0 + Duration::from_secs(60)));
    assert_eq!(t.last.len(), 1);
}

#[test]
fn an_event_wakes_one_pass() {
    let ctx = egui::Context::default();
    let pass = || ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
    // The first passes settle egui itself (fonts …).
    for _ in 0..5 {
        pass();
    }
    assert!(!ctx.has_requested_repaint());
    let (tx, rx) = mpsc::channel();
    let sink = EventSink::new(tx, ctx.clone());
    sink.send(BackendEvent::ActionFailed("a".into()));
    sink.send(BackendEvent::ActionFailed("b".into()));
    assert!(ctx.has_requested_repaint());
    pass();
    // egui's own settle pass (`request_repaint`) would still be pending here.
    assert!(!ctx.has_requested_repaint());
    assert_eq!(rx.try_iter().count(), 2);
}

#[test]
fn upload_bytes_debug_is_short() {
    let s = UploadSource::Bytes(vec![7u8; 4096].into());
    assert_eq!(format!("{s:?}"), "Bytes(4096 bytes)");
}

#[tokio::test]
async fn chat_commands_offline_answer_or_stay_silent() {
    let (tx, rx) = mpsc::channel();
    let sink = EventSink::new(tx, egui::Context::default());
    let props = ClientProps::new(&crate::config::Settings::default());
    let (mut session, mut chat) = (None, ChatBackend::default());
    let mut run = |c| handle_chat(c, &mut session, &sink, &props, &mut chat);
    run(ChatCommand::Typing { channel_id: Id(1) });
    run(ChatCommand::SearchMembers { guild_id: Id(1), query: "ab".into(), limit: 10 });
    run(ChatCommand::FetchPins { channel_id: Id(1), before: None });
    run(ChatCommand::SendWithFiles { channel_id: Id(1), content: String::new(), nonce: "n".into(), reply: None, files: Vec::new() });
    run(ChatCommand::PinMessage { channel_id: Id(1), message_id: Id(2) });
    run(ChatCommand::Forward { channel_id: Id(1), guild_id: None, message_id: Id(2), dest: Id(3), nonce: "n".into() });
    run(ChatCommand::PollVote { channel_id: Id(1), message_id: Id(2), answer_ids: vec![1], restore: vec![2] });
    run(ChatCommand::FetchPollVoters { channel_id: Id(1), message_id: Id(2), answer_id: 3, after: None });
    let poll = PollDraft { question: "Q?".into(), answers: vec!["a".into(), "b".into()], hours: 24, multi: false };
    run(ChatCommand::SendPoll { channel_id: Id(1), nonce: "n".into(), poll });
    let evs: Vec<BackendEvent> = rx.try_iter().collect();
    assert!(matches!(&evs[0], BackendEvent::Chat(ChatEvent::PinsLoaded { result: Err(_), .. })), "{evs:?}");
    assert!(matches!(&evs[1], BackendEvent::SendResult { result: Err(_), .. }));
    assert!(matches!(&evs[2], BackendEvent::ActionFailed(m) if m.contains("pin")));
    assert!(matches!(&evs[3], BackendEvent::Chat(ChatEvent::Forwarded { dest: Id(3), result: Err(_) })));
    assert!(matches!(&evs[4], BackendEvent::Chat(ChatEvent::PollVoteFailed { restore, .. }) if restore == &[2]));
    assert!(matches!(&evs[5], BackendEvent::Chat(ChatEvent::PollVoters { answer_id: 3, result: Err(_), .. })));
    assert!(matches!(&evs[6], BackendEvent::Chat(ChatEvent::PollPosted { channel_id: Id(1), result: Err(_) })));
    assert_eq!(evs.len(), 7, "typing and member search stay silent offline");
}

#[tokio::test]
async fn account_commands_offline_answer_with_their_op() {
    let (tx, rx) = mpsc::channel();
    let sink = EventSink::new(tx, egui::Context::default());
    let mut session = None;
    let kick = AccountCommand::KickMember { guild_id: Id(1), user_id: Id(2), reason: None };
    let op = kick.op();
    assert_eq!(op, AccountOp { kind: OpKind::KickMember, target: Some(Id(2)) });
    handle_account(kick, &mut session, &sink, None);
    handle_account(AccountCommand::ResolveInvite { code: "abc".into() }, &mut session, &sink, None);
    handle_account(AccountCommand::SetPersistentStatus { status: UserStatus::Dnd }, &mut session, &sink, None);
    let pw = || Secret::new("pw".into());
    handle_account(AccountCommand::ChangePassword { password: pw(), new_password: pw() }, &mut session, &sink, None);
    handle_account(AccountCommand::FinishMfa { kind: crate::api::account::MfaKind::Totp, code: pw() }, &mut session, &sink, None);
    let evs: Vec<BackendEvent> = rx.try_iter().collect();
    assert!(
        matches!(&evs[0], BackendEvent::Account(AccountEvent::Done { op: o, result: Err(e) }) if *o == op && e.starts_with("Could not kick")),
        "{evs:?}"
    );
    assert!(matches!(&evs[1], BackendEvent::Account(AccountEvent::InviteResolved { code, result: Err(_) }) if code == "abc"));
    assert!(matches!(&evs[2], BackendEvent::Account(AccountEvent::Done { op: AccountOp { kind: OpKind::SetPersistentStatus, target: None }, .. })));
    assert!(matches!(&evs[3], BackendEvent::Account(AccountEvent::Done { op: AccountOp { kind: OpKind::ChangePassword, .. }, result: Err(e) }) if e.contains("password")));
    // No pending re-check offline: the prompt closes with a hint.
    assert!(matches!(&evs[4], BackendEvent::Account(AccountEvent::Mfa(None))));
    assert!(matches!(&evs[5], BackendEvent::ActionFailed(m) if m.contains("expired")));
    assert_eq!(evs.len(), 6);
}

#[test]
fn gated_commands_keep_a_retry_copy() {
    let pw = Secret::new("pw".into());
    let gated = [
        AccountCommand::LogoutSessions { id_hashes: vec!["h".into()] },
        AccountCommand::RevokeAuthorizedApp { token_id: Id(3) },
        AccountCommand::ChangePassword { password: pw.clone(), new_password: pw.clone() },
        AccountCommand::DisableTotp,
        AccountCommand::SetSmsMfa { enable: true, password: pw.clone() },
        AccountCommand::DeleteSecurityKey { id: Id(4) },
        AccountCommand::UpdateUsername { username: "u".into(), password: pw },
    ];
    for c in gated {
        let copy = c.mfa_retry().expect("gated");
        assert_eq!(copy.op(), c.op());
    }
    assert!(AccountCommand::FetchSecurityKeys.mfa_retry().is_none());
    assert!(AccountCommand::KickMember { guild_id: Id(1), user_id: Id(2), reason: None }.mfa_retry().is_none());
}

#[test]
fn token_swap_reaches_rest_and_gateway_and_the_keyring_only_when_remembered() {
    let props = Arc::new(ClientProps::new(&crate::config::Settings::default()));
    let old = Token::parse(&"o".repeat(30)).unwrap();
    let new = Token::parse(&"n".repeat(30)).unwrap();
    for remember in [false, true] {
        let api = ApiClient::new(old.clone(), props.clone());
        let (gw, mut gw_rx) = tmpsc::unbounded_channel();
        let mut saved = Vec::new();
        // The keyring is the only store `swap_token` can write to; nothing else is passed in.
        let r = swap_token(&api, &gw, remember, new.clone(), |t| {
            saved.push(t.clone());
            Ok(())
        });
        assert!(r.is_ok());
        assert_eq!(saved, if remember { vec![new.clone()] } else { vec![] }, "remember={remember}");
        assert!(matches!(gw_rx.try_recv(), Ok(GatewayCommand::SetToken(t)) if t == new));
        assert!(api.sends(&new), "REST uses the new token");
        assert!(!format!("{:?}", GatewayCommand::SetToken(new.clone())).contains("nnnn"), "Debug stays redacted");
    }
    let api = ApiClient::new(old, props);
    let (gw, _rx) = tmpsc::unbounded_channel();
    let err = swap_token(&api, &gw, true, new, |_| Err("store locked".into()));
    assert_eq!(err, Err("store locked".into()), "a keyring failure is reported, the swap still happens");
}

#[tokio::test]
async fn quest_commands_offline_answer() {
    use crate::quests::{QuestCommand as C, QuestEvent as E};
    let (tx, rx) = mpsc::channel();
    let sink = EventSink::new(tx, egui::Context::default());
    let mut session = None;
    for c in [
        C::Fetch,
        C::Enroll { quest_id: Id(1), sealed: None },
        C::VideoProgress { quest_id: Id(1), timestamp: 10 },
        C::Claim { quest_id: Id(1), platform: 0, sealed: None },
        C::RewardCode { quest_id: Id(1) },
    ] {
        handle_quests(c, &mut session, &sink);
    }
    let evs: Vec<BackendEvent> = rx.try_iter().collect();
    assert!(matches!(&evs[0], BackendEvent::Quests(E::Loaded(Err(e))) if e == "Not connected"), "{evs:?}");
    assert!(matches!(&evs[1], BackendEvent::Quests(E::Failed { stop_video: false, .. })));
    assert!(matches!(&evs[2], BackendEvent::Quests(E::Failed { stop_video: true, .. })));
    assert!(matches!(&evs[3], BackendEvent::Quests(E::Failed { stop_video: false, .. })));
    assert!(matches!(&evs[4], BackendEvent::Quests(E::Code { code: Err(_), .. })));
    assert_eq!(evs.len(), 5, "the Orbs balance stays silent");
}
