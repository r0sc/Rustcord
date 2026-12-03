//! Account and server-administration requests, answers and the handler behind `Command::Account`.

use super::*;
use crate::api::auth::{CaptchaAnswer, CaptchaChallenge};
use crate::api::guild_admin::{Extra, ExtraKind, Join};
use crate::auth::Secret;

mod patches;
pub use patches::*;

/// Account, settings and server-administration requests (FEATURES_NOTES Part 3). Each is one
/// user action; destructive ones (leave, delete channel/role/emoji/invite, kick, ban) are sent
/// only after the UI's confirmation. Writes answer `AccountEvent::Done` keyed by `op()`; what
/// changed arrives through the gateway (USER_UPDATE, GUILD_*, CHANNEL_*, GUILD_ROLE_*,
/// GUILD_BAN_*, GUILD_EMOJIS_UPDATE, USER_SETTINGS_PROTO_UPDATE, USER_GUILD_SETTINGS_UPDATE).
/// Never retried on 4xx (a join Discord wants a captcha for is retried once, with the user's answer); 401/60003
/// (`ApiError::MfaRequired`) an error without logout. Images are files the user picked,
/// size-checked and sent as data URIs (`api::account::image_data_uri`). Routes and bodies are
/// in the `api/account.rs` / `api/guild_admin.rs` doc comments.
#[derive(Debug, Clone)]
#[allow(dead_code, reason = "sent by the account/server UI, which is not built yet")]
pub enum AccountCommand {
    // ----- settings proto (§3.1, §3.9). GET settings-proto/1, edit one top-level field
    // (unknown subfields kept), PATCH only that field; `out_of_date` -> one re-GET + re-PATCH.
    /// Saved status (field 11.1): the PATCH only; the UI sends `ChatCommand::SetStatus` (op 3) first.
    SetPersistentStatus { status: UserStatus },
    /// Custom status (field 11.2): text ≤ 128 chars and/or emoji; both None clears it.
    /// `expires_at_ms` unix ms, None = never. The op 3 follows the USER_SETTINGS_UPDATE echo
    /// (the gateway re-sends presence when the saved custom status changes).
    SetCustomStatus { text: Option<String>, emoji: Option<Emoji>, expires_at_ms: Option<u64> },
    /// Server bar order and folders (field 14.1): the **whole** list, from
    /// `AppState::move_guild` or an edited copy of `account.settings.folders`. Debounce drags
    /// 1-2 s in the UI.
    SetGuildFolders { folders: Vec<GuildFolder> },
    /// Any other synced option (Settings pages, docs/SETTINGS_NOTES.md): these (path, value)
    /// pairs inside top-level field `top`, nothing else. USER_SETTINGS_PROTO_UPDATE echoes it.
    SetSetting { top: u32, values: Vec<(Vec<u32>, crate::api::settings_proto::SettingValue)> },
    // ----- Settings lists (docs/SETTINGS_NOTES.md §1); each opening of the page fetches once.
    /// `GET /auth/sessions` -> `SessionsLoaded` (Devices).
    FetchSessions,
    /// `POST /auth/sessions/logout {session_id_hashes}` (1-64; confirm first), then the list.
    LogoutSessions { id_hashes: Vec<String> },
    /// `GET /oauth2/tokens` -> `AuthorizedAppsLoaded`.
    FetchAuthorizedApps,
    /// `DELETE /oauth2/tokens/{id}` (confirm first), then the list.
    RevokeAuthorizedApp { token_id: Id },
    /// `GET /users/@me/consent` -> `ConsentsLoaded` (Data & Privacy).
    FetchConsents,
    /// `GET /safety-hub/@me` -> `StandingLoaded` (My Account > Account Standing, read-only).
    FetchStanding,
    /// `POST /users/@me/consent {grant, revoke}` ("usage_statistics", "personalization"), then
    /// the consents.
    SetConsents { grant: Vec<String>, revoke: Vec<String> },
    // ----- own account and profile (§3.2). USER_UPDATE refreshes `AppState::me`.
    /// `PATCH /users/@me {"global_name"}` (1-32 chars; None = clear).
    UpdateGlobalName { name: Option<String> },
    /// `PATCH /users/@me {"avatar"}`: a picked image file, None = remove.
    UpdateAvatar { path: Option<PathBuf> },
    /// `PATCH /users/@me/profile {"banner"}` (Nitro): a picked image file, None = remove.
    UpdateBanner { path: Option<PathBuf> },
    /// `PATCH /users/@me/profile {"bio"}` (≤ `api::account::BIO_MAX` chars, `""` clears).
    UpdateBio { bio: String },
    /// `PATCH /users/@me/profile {"pronouns"}` (≤ 40 chars, `""` clears).
    UpdatePronouns { pronouns: String },
    /// `PATCH /users/@me/profile {"accent_color"}` (0xRRGGBB, None = clear).
    UpdateAccentColor { color: Option<u32> },
    /// `PATCH /users/@me {"username","password"}` (needs the current password; may need the
    /// 2FA re-check: `AccountEvent::Mfa`).
    UpdateUsername { username: String, password: Secret },
    /// Email: the code to the current inbox, then the new address with that code (one request
    /// each; 2FA and password checks go through the settings prompt; sequence unverified).
    RequestEmailCode,
    /// The composer banner's Resend email: the verification mail again (`POST /auth/verify/resend`).
    ResendVerification,
    ChangeEmail { email: String, code: Secret },
    /// Phone: the SMS code, the number with its code, and removing it.
    RequestPhoneCode { phone: String },
    SetPhone { phone: String, code: Secret },
    RemovePhone,
    /// Data & privacy: Discord emails a copy of my data (`POST /users/@me/harvest`).
    RequestDataExport,
    // ----- Password and Authentication (SETTINGS_NOTES §1 Account, FEATURES_NOTES §0.2, §3.2).
    // A rotated token replaces the session's everywhere: REST, the gateway (re-identify) and
    // the keyring only if this login is remembered; never a file. Commands marked "2FA" may
    // first answer `AccountEvent::Mfa(Some(prompt))`: the backend keeps the command (and the
    // ticket) until `FinishMfa` (then retries it once) or `CancelMfa`.
    /// `PATCH /users/@me {"password","new_password"}` (new: 8-72 chars). 2FA.
    ChangePassword { password: Secret, new_password: Secret },
    /// Authenticator step 1: is the password right (60005)? -> `Done`.
    CheckTotpPassword { password: Secret },
    /// Authenticator step 2 with the secret shown as QR code and the app's code ->
    /// `BackupCodes` (to show once).
    EnableTotp { password: Secret, secret: Secret, code: Secret },
    /// Remove the authenticator app (confirm first). 2FA.
    DisableTotp,
    /// SMS backup on / off (needs the authenticator app and a verified phone). 2FA.
    SetSmsMfa { enable: bool, password: Secret },
    /// `GET …/mfa/webauthn/credentials` -> `SecurityKeysLoaded`.
    FetchSecurityKeys,
    /// Rename a security key, then the list.
    RenameSecurityKey { id: Id, name: String },
    /// Delete a security key (confirm first), then the list. 2FA.
    DeleteSecurityKey { id: Id },
    /// View Backup Codes step 1 (password) -> `CodesNonce`; Discord emails a key.
    BackupCodesChallenge { password: Secret },
    /// Step 2: the emailed key and step 1's nonce (`regenerate_nonce` for new codes) ->
    /// `BackupCodes`.
    ViewBackupCodes { key: Secret, nonce: Secret, regenerate: bool },
    /// Pass the open 2FA prompt with this code (or password), then .map(|retry| Gate { op, retry: Retry::Account(retry), finish }) its action once.
    FinishMfa { kind: crate::api::account::MfaKind, code: Secret },
    /// Text the prompt's SMS code -> `Mfa(Some)` with `sms_phone`.
    MfaSms,
    /// Close the prompt: its action and ticket are dropped.
    CancelMfa,
    /// Equip / unequip a collectible, display-name style or profile theme for real
    /// (`CosmeticsPatch`; only owned items, name style / theme only with Nitro: the editor
    /// checks). Only on the editor's "Apply to account" / "Remove" click.
    UpdateCosmetics { patch: crate::api::collectibles::CosmeticsPatch },
    /// `PUT /users/@me/clan`: wear the tag of this server (`Some`) or none (`None`). USER_UPDATE follows.
    /// The route is unconfirmed.
    SetServerTag { guild_id: Option<Id> },
    /// `PATCH /guilds/{g}/members/@me` with the set fields: my avatar, banner, About me and pronouns
    /// in this server (Nitro; the nickname is `SetMyNick`). GUILD_MEMBER_UPDATE follows. The field
    /// names are unconfirmed.
    SetServerProfile { guild_id: Id, patch: ServerProfilePatch },
    // ----- guilds (§3.3)
    /// `POST /guilds` (name 2-100, optional icon file) -> `Done(Some(guild id))`; the state
    /// opens the guild when its GUILD_CREATE arrives.
    CreateGuild { name: String, icon: Option<PathBuf> },
    /// `GET /guilds/templates/{code}` -> `TemplateResolved`. Sent on the user's Continue click in
    /// Add a server > Start from a template, never on its own.
    ResolveTemplate { code: String },
    /// `POST /guilds/templates/{code} {"name","icon"}` on the user's Create click -> `Done(Some(guild
    /// id))`; the state opens the guild when its GUILD_CREATE arrives.
    CreateGuildFromTemplate { code: String, name: String, icon: Option<PathBuf> },
    /// `DELETE /users/@me/guilds/{g} {"lurking":false}` (not for the owner). GUILD_DELETE follows.
    LeaveGuild { guild_id: Id },
    /// `PATCH /guilds/{g}` with the set fields (MANAGE_GUILD). GUILD_UPDATE follows.
    UpdateGuild { guild_id: Id, patch: GuildPatch },
    /// `PATCH /guilds/{g} {"owner_id"}` (owner only; 2FA ticket when I have 2FA). Not undoable.
    TransferOwnership { guild_id: Id, user_id: Id },
    /// `POST /guilds/{g}/delete` (owner only; 2FA ticket when I have 2FA). GUILD_DELETE follows.
    DeleteGuild { guild_id: Id },
    /// `POST /guilds/{g}/mfa {"level"}`: 1 = moderators need 2FA, 0 = not (owner only, and only
    /// with 2FA on my own account; 2FA ticket). GUILD_UPDATE carries the new `mfa_level`.
    SetGuildMfa { guild_id: Id, level: u8 },
    // ----- channels (§3.4, MANAGE_CHANNELS)
    /// `POST /guilds/{g}/channels {"name","type","parent_id"}`; `kind` 0/2/4/5/13/15 ->
    /// `Done(Some(channel id))`; the state opens it (text-like kinds) once known.
    CreateChannel { guild_id: Id, name: String, kind: u8, parent_id: Option<Id> },
    /// `PATCH /channels/{c}` with the set fields. CHANNEL_UPDATE follows.
    UpdateChannel { channel_id: Id, patch: ChannelPatch },
    /// `DELETE /channels/{c}` (confirm first). CHANNEL_DELETE follows.
    DeleteChannel { channel_id: Id },
    /// `PATCH /channels/{c} {"permission_overwrites"}`: the channel's overwrites become exactly
    /// these (the category's, for "Sync now"). MANAGE_ROLES.
    SyncChannelPermissions { channel_id: Id, overwrites: Vec<crate::model::Overwrite> },
    /// `PATCH /guilds/{g}/channels [...]`: the whole affected sorting bucket, contiguous positions.
    ReorderChannels { guild_id: Id, positions: Vec<ChannelPosition> },
    /// `PUT /channels/{c}/permissions/{overwrite.id}` (MANAGE_ROLES; only bits I have).
    SetPermissionOverwrite { channel_id: Id, overwrite: Overwrite },
    /// `DELETE /channels/{c}/permissions/{target}`.
    DeletePermissionOverwrite { channel_id: Id, target_id: Id },
    // ----- roles (§3.5, MANAGE_ROLES; only roles below my highest role)
    /// `POST /guilds/{g}/roles` -> `Done(Some(role id))`. GUILD_ROLE_CREATE follows.
    CreateRole { guild_id: Id, role: RolePatch },
    /// `PATCH /guilds/{g}/roles/{r}` with the set fields.
    UpdateRole { guild_id: Id, role_id: Id, patch: RolePatch },
    /// `DELETE /guilds/{g}/roles/{r}` (confirm first).
    DeleteRole { guild_id: Id, role_id: Id },
    /// `PATCH /guilds/{g}/roles [{"id","position"}]` (@everyone stays 0).
    ReorderRoles { guild_id: Id, positions: Vec<(Id, i32)> },
    /// `PUT /guilds/{g}/members/{u}/roles/{r}`.
    AddMemberRole { guild_id: Id, user_id: Id, role_id: Id },
    /// `DELETE /guilds/{g}/members/{u}/roles/{r}`.
    RemoveMemberRole { guild_id: Id, user_id: Id, role_id: Id },
    // ----- members and moderation (§3.6). `reason` -> `X-Audit-Log-Reason`.
    /// `PATCH /guilds/{g}/members/@me {"nick"}` (CHANGE_NICKNAME; None/"" = reset).
    SetMyNick { guild_id: Id, nick: Option<String> },
    /// `PATCH /guilds/{g}/members/{u} {"nick"}` (MANAGE_NICKNAMES).
    SetNick { guild_id: Id, user_id: Id, nick: Option<String> },
    /// `DELETE /guilds/{g}/members/{u}` (KICK_MEMBERS; confirm first).
    KickMember { guild_id: Id, user_id: Id, reason: Option<String> },
    /// `PUT /guilds/{g}/bans/{u} {"delete_message_seconds"}` (0..=604800; BAN_MEMBERS; confirm
    /// first). GUILD_BAN_ADD follows.
    BanMember { guild_id: Id, user_id: Id, reason: Option<String>, delete_message_seconds: u32 },
    /// `DELETE /guilds/{g}/bans/{u}`. GUILD_BAN_REMOVE follows.
    Unban { guild_id: Id, user_id: Id },
    /// `GET /guilds/{g}/bans?limit=1000[&after=<user id>]` -> `BansLoaded`.
    FetchBans { guild_id: Id, after: Option<Id> },
    // ----- emoji (§3.7, CREATE/MANAGE_GUILD_EXPRESSIONS)
    /// `POST /guilds/{g}/emojis {"name","image"}` (name `[A-Za-z0-9_]{2,32}`, ≤ 256 KiB after
    /// downscaling). GUILD_EMOJIS_UPDATE follows.
    UploadEmoji { guild_id: Id, name: String, path: PathBuf },
    /// `DELETE /guilds/{g}/emojis/{e}` (confirm first).
    DeleteEmoji { guild_id: Id, emoji_id: Id },
    /// `PATCH /guilds/{g}/emojis/{e} {"name","roles"}`; `roles` empty = everyone may use it.
    /// GUILD_EMOJIS_UPDATE follows (it carries no roles: the page asks `FetchServerExtra` again).
    UpdateEmoji { guild_id: Id, emoji_id: Id, name: String, roles: Vec<Id> },
    // ----- invites (§3.8). INVITE_* dispatches never reach users: lists come from REST.
    /// `POST /channels/{c}/invites` (`max_age` s 0..=5184000, 0 = never; `max_uses` 0..=100,
    /// 0 = unlimited) -> `InviteCreated` (`Ok(None)` = invites paused for the guild).
    CreateInvite { channel_id: Id, max_age: u32, max_uses: u32, temporary: bool },
    /// `CreateInvite` that also gives these roles to whoever joins with it.
    CreateRoleInvite { channel_id: Id, max_age: u32, max_uses: u32, temporary: bool, role_ids: Vec<Id> },
    /// `GET /invites/{code}?with_counts=true&with_expiration=true` -> `InviteResolved`. Only for
    /// invites on screen, gated by `AppState::request_invite`.
    ResolveInvite { code: String },
    /// `POST /invites/{code}` after the user confirmed -> `Done(Some(guild id))` (opened once
    /// GUILD_CREATE arrives). A captcha demand -> `JoinCaptcha`; the answer comes back as `JoinWithCaptcha`.
    /// The ids come from the resolved preview (`X-Context-Properties`); None when unknown.
    AcceptInvite { code: String, guild_id: Option<Id>, channel_id: Option<Id>, channel_type: Option<u8> },
    /// `DELETE /invites/{code}` (confirm first).
    DeleteInvite { code: String },
    /// `GET /guilds/{g}/invites` (MANAGE_GUILD) -> `InvitesLoaded`.
    FetchGuildInvites { guild_id: Id },
    // ----- notification settings (§3.10). USER_GUILD_SETTINGS_UPDATE follows.
    /// `PATCH /users/@me/guilds/{g}/settings` (`None` = DMs: `/users/@me/guilds/@me/settings`).
    UpdateGuildNotifications { guild_id: Option<Id>, patch: NotificationPatch },
    /// Same route with `{"channel_overrides":{"<c>":{…}}}`; `guild_id` = the channel's guild
    /// (None for a DM). `suppress_*` are ignored here.
    UpdateChannelOverride { guild_id: Option<Id>, channel_id: Id, patch: NotificationPatch },
    /// `GET /voice/regions` when Edit channel's region list opens; the answer waits in
    /// `api::guild_admin::voice_regions_known` (the page keeps its fixed list until then).
    FetchVoiceRegions,
    /// `GET /users/@me/email-settings` when the Notifications page opens; the answer waits in
    /// `api::account::email_settings_known` (UNCONFIRMED wire format).
    FetchEmailSettings,
    /// `PATCH /users/@me/email-settings`: the categories one click switched (one request).
    SetEmailSettings { changes: Vec<(&'static str, bool)> },
    // ----- server tag card (docs/GUILD_CARD_NOTES.md), each on the user's click.
    /// `GET /guilds/{g}/profile` -> `GuildProfileLoaded`. Gated by
    /// `AppState::request_guild_profile`.
    FetchGuildProfile { guild_id: Id },
    /// `PUT /guilds/{g}/members/@me?lurker=false` (discoverable servers) -> `Done(Some(guild))`
    /// (opened once GUILD_CREATE arrives). A captcha demand -> `JoinCaptcha`, as `AcceptInvite`.
    JoinGuild { guild_id: Id },
    /// `GET /guilds/{g}/member-verification` -> `VerificationLoaded`.
    FetchMemberVerification { guild_id: Id },
    /// `GET /guilds/{g}` -> `GuildConfigLoaded`: the settings the cached guild does not keep
    /// (inactive and system channels, verification level, features). Sent when a server
    /// settings page opens and after its save.
    FetchGuildConfig { guild_id: Id },
    /// `PUT /guilds/{g}/requests/@me` with every form field and its `response` -> `Done(Some(g))`
    /// when approved at once (rules only: I am in), `Done(None)` when it waits for review.
    SubmitJoinRequest { guild_id: Id, version: Option<String>, form_fields: Vec<serde_json::Value> },
    /// A join Discord wanted a captcha for (`AccountEvent::JoinCaptcha`), sent again with the
    /// widget's token the user got by solving it. `retry` is that join (`AcceptInvite` or
    /// `JoinGuild`). Only the webview (Windows, macOS) sends one.
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
    JoinWithCaptcha { retry: Box<AccountCommand>, key: Secret, challenge: CaptchaChallenge },
    /// The captcha was cancelled, timed out or could not be shown: that join (`op`) fails.
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
    CancelJoinCaptcha { op: AccountOp, unavailable: bool },
    // ----- the small server pages (Stickers, ...); no gateway event, so the page fetches again after a write.
    /// A page's own data -> `ServerExtra`.
    FetchServerExtra { guild_id: Id, kind: ExtraKind },
    /// `POST /guilds/{g}/stickers` (multipart; a PNG is fitted to 320×320, an animated one must
    /// be that size already; ≤ 512 KB).
    UploadSticker { guild_id: Id, name: String, description: String, tags: String, path: PathBuf },
    /// `PATCH /guilds/{g}/stickers/{s}`.
    UpdateSticker { guild_id: Id, sticker_id: Id, name: String, description: String, tags: String },
    /// `DELETE /guilds/{g}/stickers/{s}` (confirm first).
    DeleteSticker { guild_id: Id, sticker_id: Id },
    /// `PATCH /guilds/{g}/vanity-url {"code"}` (lowercase letters, digits, dashes; None removes
    /// the link). Boost level 3 or the VANITY_URL feature; the page asks `FetchServerExtra` again.
    SetVanity { guild_id: Id, code: Option<String> },
    /// `PATCH /guilds/{g}/widget {"enabled","channel_id"}` (Manage Server).
    SetWidget { guild_id: Id, enabled: bool, channel_id: Option<Id> },
    /// `POST /guilds/{g}/templates {"name","description"}` (name 1-100, description ≤ 120; Manage
    /// Server). A server has one template.
    CreateTemplate { guild_id: Id, name: String, description: String },
    /// `PUT /guilds/{g}/templates/{code}`: the template takes the server as it is now.
    SyncTemplate { guild_id: Id, code: String },
    /// `DELETE /guilds/{g}/templates/{code}` (confirm first).
    DeleteTemplate { guild_id: Id, code: String },
    /// `DELETE /guilds/{g}/integrations/{id}` (confirm first; an app's bot leaves with it). Manage
    /// Server; the page asks `FetchServerExtra` again.
    DeleteIntegration { guild_id: Id, integration_id: Id },
    /// `POST /channels/{c}/webhooks {"name","avatar"}` (name 1-80; Manage Webhooks); the page
    /// asks `FetchServerExtra` again.
    CreateWebhook { channel_id: Id, name: String, avatar: Option<PathBuf> },
    /// `PATCH /webhooks/{id}`: name, target channel and, when `Some`, the avatar (`Some(None)`
    /// removes it).
    UpdateWebhook { webhook_id: Id, name: String, channel_id: Id, avatar: Option<Option<PathBuf>> },
    /// `DELETE /webhooks/{id}` (confirm first).
    DeleteWebhook { webhook_id: Id },
    /// `PUT /guilds/{g}/roles/{r}/connections/configuration` with `body` (`RoleLinks::body`: the
    /// answer read before, its requirements edited). Manage Roles. UNCONFIRMED wire format.
    SetRoleLinks { guild_id: Id, role_id: Id, body: serde_json::Value },
    /// `POST /guilds/{g}/soundboard-sounds` (an MP3 or Ogg file of at most 512 KB and 5.2 s, checked
    /// first; `volume` 0.0-1.0; `emoji` a unicode emoji). Create Expressions. The gateway's
    /// GUILD_SOUNDBOARD_SOUND_CREATE updates the store the page reads.
    UploadSound { guild_id: Id, name: String, path: PathBuf, volume: f32, emoji: Option<String> },
    /// `PATCH /guilds/{g}/soundboard-sounds/{id}` (Manage Expressions); `emoji` None leaves it, Some(None) clears it.
    UpdateSound { guild_id: Id, sound_id: Id, name: String, volume: f32, emoji: Option<Option<String>> },
    /// `DELETE /guilds/{g}/soundboard-sounds/{id}` (confirm first).
    DeleteSound { guild_id: Id, sound_id: Id },
    /// `POST /guilds/{g}/auto-moderation/rules` (no `rule_id`) or `PATCH .../rules/{id}` with
    /// `body` (`RuleForm::body`, or `{"enabled"}` for a switch): one request per Save. Manage
    /// Server; the page asks `FetchServerExtra` again.
    SaveAutoModRule { guild_id: Id, rule_id: Option<Id>, body: serde_json::Value },
    /// `DELETE /guilds/{g}/auto-moderation/rules/{id}` (confirm first).
    DeleteAutoModRule { guild_id: Id, rule_id: Id },
    /// `PATCH /guilds/{g}/requests/id/{r}`: approve one application, or decline it with a reason of
    /// up to 160 characters the applicant sees. Kick Members; one click, one request. UNCONFIRMED
    /// wire format. The page asks `FetchServerExtra` again.
    ActionJoinRequest { guild_id: Id, request_id: Id, approve: bool, reason: Option<String> },
    /// Members page: one page of `POST /guilds/{g}/members-search` -> `ServerExtra` (`Extra::Members`).
    /// The wire format is unconfirmed.
    SearchMembers { guild_id: Id, query: crate::api::guild_admin::members::MemberQuery },
}

/// Which action an `AccountEvent::Done` answers: the command kind plus its main target (see
/// `AccountCommand::op`). The UI keeps it to show progress (`AccountState::begin`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AccountOp {
    pub kind: OpKind,
    /// The guild / channel / role / member / emoji the command is about; None for my own
    /// settings and profile, invite codes and DM notification settings.
    pub target: Option<Id>,
}

/// One per `AccountCommand` variant, same names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OpKind {
    SetPersistentStatus,
    SetCustomStatus,
    SetGuildFolders,
    /// Target: the top-level field number.
    SetSetting,
    FetchSessions,
    LogoutSessions,
    FetchAuthorizedApps,
    RevokeAuthorizedApp,
    FetchConsents,
    FetchStanding,
    SetConsents,
    UpdateGlobalName,
    UpdateAvatar,
    UpdateBanner,
    UpdateBio,
    UpdatePronouns,
    UpdateAccentColor,
    UpdateUsername,
    RequestEmailCode,
    ResendVerification,
    ChangeEmail,
    RequestPhoneCode,
    SetPhone,
    RemovePhone,
    RequestDataExport,
    ChangePassword,
    CheckTotpPassword,
    EnableTotp,
    DisableTotp,
    SetSmsMfa,
    FetchSecurityKeys,
    /// Target: the key.
    RenameSecurityKey,
    /// Target: the key.
    DeleteSecurityKey,
    BackupCodesChallenge,
    ViewBackupCodes,
    FinishMfa,
    MfaSms,
    CancelMfa,
    UpdateCosmetics,
    SetServerTag,
    SetServerProfile,
    CreateGuild,
    CreateGuildFromTemplate,
    LeaveGuild,
    UpdateGuild,
    TransferOwnership,
    DeleteGuild,
    SetGuildMfa,
    CreateChannel,
    UpdateChannel,
    DeleteChannel,
    SyncChannelPermissions,
    ReorderChannels,
    SetPermissionOverwrite,
    DeletePermissionOverwrite,
    CreateRole,
    UpdateRole,
    DeleteRole,
    ReorderRoles,
    AddMemberRole,
    RemoveMemberRole,
    SetMyNick,
    SetNick,
    KickMember,
    BanMember,
    Unban,
    FetchBans,
    UploadEmoji,
    DeleteEmoji,
    UpdateEmoji,
    CreateInvite,
    ResolveInvite,
    ResolveTemplate,
    AcceptInvite,
    DeleteInvite,
    FetchGuildInvites,
    UpdateGuildNotifications,
    FetchVoiceRegions,
    FetchEmailSettings,
    SetEmailSettings,
    UpdateChannelOverride,
    FetchGuildProfile,
    JoinGuild,
    FetchMemberVerification,
    FetchGuildConfig,
    SubmitJoinRequest,
    JoinWithCaptcha,
    CancelJoinCaptcha,
    FetchServerExtra,
    UploadSticker,
    UpdateSticker,
    DeleteSticker,
    SetVanity,
    SetWidget,
    CreateTemplate,
    SyncTemplate,
    DeleteTemplate,
    DeleteIntegration,
    CreateWebhook,
    UpdateWebhook,
    DeleteWebhook,
    SetRoleLinks,
    UploadSound,
    UpdateSound,
    DeleteSound,
    SaveAutoModRule,
    DeleteAutoModRule,
    ActionJoinRequest,
    SearchMembers,
}

impl AccountCommand {
    /// The key its `AccountEvent::Done` carries.
    pub fn op(&self) -> AccountOp {
        use AccountCommand as C;
        let (kind, target) = match self {
            C::SetPersistentStatus { .. } => (OpKind::SetPersistentStatus, None),
            C::SetCustomStatus { .. } => (OpKind::SetCustomStatus, None),
            C::SetGuildFolders { .. } => (OpKind::SetGuildFolders, None),
            C::SetSetting { top, .. } => (OpKind::SetSetting, Some(Id(u64::from(*top)))),
            C::FetchSessions => (OpKind::FetchSessions, None),
            C::LogoutSessions { .. } => (OpKind::LogoutSessions, None),
            C::FetchAuthorizedApps => (OpKind::FetchAuthorizedApps, None),
            C::RevokeAuthorizedApp { token_id } => (OpKind::RevokeAuthorizedApp, Some(*token_id)),
            C::FetchConsents => (OpKind::FetchConsents, None),
            C::FetchStanding => (OpKind::FetchStanding, None),
            C::SetConsents { .. } => (OpKind::SetConsents, None),
            C::UpdateGlobalName { .. } => (OpKind::UpdateGlobalName, None),
            C::UpdateAvatar { .. } => (OpKind::UpdateAvatar, None),
            C::UpdateBanner { .. } => (OpKind::UpdateBanner, None),
            C::UpdateBio { .. } => (OpKind::UpdateBio, None),
            C::UpdatePronouns { .. } => (OpKind::UpdatePronouns, None),
            C::UpdateAccentColor { .. } => (OpKind::UpdateAccentColor, None),
            C::UpdateUsername { .. } => (OpKind::UpdateUsername, None),
            C::RequestEmailCode => (OpKind::RequestEmailCode, None),
            C::ResendVerification => (OpKind::ResendVerification, None),
            C::ChangeEmail { .. } => (OpKind::ChangeEmail, None),
            C::RequestPhoneCode { .. } => (OpKind::RequestPhoneCode, None),
            C::SetPhone { .. } => (OpKind::SetPhone, None),
            C::RemovePhone => (OpKind::RemovePhone, None),
            C::RequestDataExport => (OpKind::RequestDataExport, None),
            C::ChangePassword { .. } => (OpKind::ChangePassword, None),
            C::CheckTotpPassword { .. } => (OpKind::CheckTotpPassword, None),
            C::EnableTotp { .. } => (OpKind::EnableTotp, None),
            C::DisableTotp => (OpKind::DisableTotp, None),
            C::SetSmsMfa { .. } => (OpKind::SetSmsMfa, None),
            C::FetchSecurityKeys => (OpKind::FetchSecurityKeys, None),
            C::RenameSecurityKey { id, .. } => (OpKind::RenameSecurityKey, Some(*id)),
            C::DeleteSecurityKey { id } => (OpKind::DeleteSecurityKey, Some(*id)),
            C::BackupCodesChallenge { .. } => (OpKind::BackupCodesChallenge, None),
            C::ViewBackupCodes { .. } => (OpKind::ViewBackupCodes, None),
            C::FinishMfa { .. } => (OpKind::FinishMfa, None),
            C::MfaSms => (OpKind::MfaSms, None),
            C::CancelMfa => (OpKind::CancelMfa, None),
            C::UpdateCosmetics { .. } => (OpKind::UpdateCosmetics, None),
            C::SetServerTag { .. } => (OpKind::SetServerTag, None),
            C::SetServerProfile { guild_id, .. } => (OpKind::SetServerProfile, Some(*guild_id)),
            C::CreateGuild { .. } => (OpKind::CreateGuild, None),
            C::CreateGuildFromTemplate { .. } => (OpKind::CreateGuildFromTemplate, None),
            C::ResolveTemplate { .. } => (OpKind::ResolveTemplate, None),
            C::LeaveGuild { guild_id } => (OpKind::LeaveGuild, Some(*guild_id)),
            C::UpdateGuild { guild_id, .. } => (OpKind::UpdateGuild, Some(*guild_id)),
            C::TransferOwnership { guild_id, .. } => (OpKind::TransferOwnership, Some(*guild_id)),
            C::DeleteGuild { guild_id } => (OpKind::DeleteGuild, Some(*guild_id)),
            C::SetGuildMfa { guild_id, .. } => (OpKind::SetGuildMfa, Some(*guild_id)),
            C::CreateChannel { guild_id, .. } => (OpKind::CreateChannel, Some(*guild_id)),
            C::UpdateChannel { channel_id, .. } => (OpKind::UpdateChannel, Some(*channel_id)),
            C::DeleteChannel { channel_id } => (OpKind::DeleteChannel, Some(*channel_id)),
            C::SyncChannelPermissions { channel_id, .. } => (OpKind::SyncChannelPermissions, Some(*channel_id)),
            C::ReorderChannels { guild_id, .. } => (OpKind::ReorderChannels, Some(*guild_id)),
            C::SetPermissionOverwrite { channel_id, .. } => (OpKind::SetPermissionOverwrite, Some(*channel_id)),
            C::DeletePermissionOverwrite { channel_id, .. } => (OpKind::DeletePermissionOverwrite, Some(*channel_id)),
            C::CreateRole { guild_id, .. } => (OpKind::CreateRole, Some(*guild_id)),
            C::UpdateRole { role_id, .. } => (OpKind::UpdateRole, Some(*role_id)),
            C::DeleteRole { role_id, .. } => (OpKind::DeleteRole, Some(*role_id)),
            C::ReorderRoles { guild_id, .. } => (OpKind::ReorderRoles, Some(*guild_id)),
            C::AddMemberRole { user_id, .. } => (OpKind::AddMemberRole, Some(*user_id)),
            C::RemoveMemberRole { user_id, .. } => (OpKind::RemoveMemberRole, Some(*user_id)),
            C::SetMyNick { guild_id, .. } => (OpKind::SetMyNick, Some(*guild_id)),
            C::SetNick { user_id, .. } => (OpKind::SetNick, Some(*user_id)),
            C::KickMember { user_id, .. } => (OpKind::KickMember, Some(*user_id)),
            C::BanMember { user_id, .. } => (OpKind::BanMember, Some(*user_id)),
            C::Unban { user_id, .. } => (OpKind::Unban, Some(*user_id)),
            C::FetchBans { guild_id, .. } => (OpKind::FetchBans, Some(*guild_id)),
            C::UploadEmoji { guild_id, .. } => (OpKind::UploadEmoji, Some(*guild_id)),
            C::DeleteEmoji { emoji_id, .. } => (OpKind::DeleteEmoji, Some(*emoji_id)),
            C::UpdateEmoji { emoji_id, .. } => (OpKind::UpdateEmoji, Some(*emoji_id)),
            C::CreateInvite { channel_id, .. } | C::CreateRoleInvite { channel_id, .. } => (OpKind::CreateInvite, Some(*channel_id)),
            C::ResolveInvite { .. } => (OpKind::ResolveInvite, None),
            C::AcceptInvite { .. } => (OpKind::AcceptInvite, None),
            C::DeleteInvite { .. } => (OpKind::DeleteInvite, None),
            C::FetchGuildInvites { guild_id } => (OpKind::FetchGuildInvites, Some(*guild_id)),
            C::UpdateGuildNotifications { guild_id, .. } => (OpKind::UpdateGuildNotifications, *guild_id),
            C::UpdateChannelOverride { channel_id, .. } => (OpKind::UpdateChannelOverride, Some(*channel_id)),
            C::FetchVoiceRegions => (OpKind::FetchVoiceRegions, None),
            C::FetchEmailSettings => (OpKind::FetchEmailSettings, None),
            C::SetEmailSettings { .. } => (OpKind::SetEmailSettings, None),
            C::FetchGuildProfile { guild_id } => (OpKind::FetchGuildProfile, Some(*guild_id)),
            C::JoinGuild { guild_id } => (OpKind::JoinGuild, Some(*guild_id)),
            C::FetchMemberVerification { guild_id } => (OpKind::FetchMemberVerification, Some(*guild_id)),
            C::FetchGuildConfig { guild_id } => (OpKind::FetchGuildConfig, Some(*guild_id)),
            C::SubmitJoinRequest { guild_id, .. } => (OpKind::SubmitJoinRequest, Some(*guild_id)),
            C::JoinWithCaptcha { .. } => (OpKind::JoinWithCaptcha, None),
            C::CancelJoinCaptcha { .. } => (OpKind::CancelJoinCaptcha, None),
            C::FetchServerExtra { guild_id, .. } => (OpKind::FetchServerExtra, Some(*guild_id)),
            C::UploadSticker { guild_id, .. } => (OpKind::UploadSticker, Some(*guild_id)),
            C::UpdateSticker { sticker_id, .. } => (OpKind::UpdateSticker, Some(*sticker_id)),
            C::DeleteSticker { sticker_id, .. } => (OpKind::DeleteSticker, Some(*sticker_id)),
            C::SetVanity { guild_id, .. } => (OpKind::SetVanity, Some(*guild_id)),
            C::SetWidget { guild_id, .. } => (OpKind::SetWidget, Some(*guild_id)),
            C::CreateTemplate { guild_id, .. } => (OpKind::CreateTemplate, Some(*guild_id)),
            C::SyncTemplate { guild_id, .. } => (OpKind::SyncTemplate, Some(*guild_id)),
            C::DeleteTemplate { guild_id, .. } => (OpKind::DeleteTemplate, Some(*guild_id)),
            C::DeleteIntegration { integration_id, .. } => (OpKind::DeleteIntegration, Some(*integration_id)),
            C::CreateWebhook { channel_id, .. } => (OpKind::CreateWebhook, Some(*channel_id)),
            C::UpdateWebhook { webhook_id, .. } => (OpKind::UpdateWebhook, Some(*webhook_id)),
            C::DeleteWebhook { webhook_id } => (OpKind::DeleteWebhook, Some(*webhook_id)),
            C::SetRoleLinks { role_id, .. } => (OpKind::SetRoleLinks, Some(*role_id)),
            C::UploadSound { guild_id, .. } => (OpKind::UploadSound, Some(*guild_id)),
            C::UpdateSound { sound_id, .. } => (OpKind::UpdateSound, Some(*sound_id)),
            C::DeleteSound { sound_id, .. } => (OpKind::DeleteSound, Some(*sound_id)),
            C::SaveAutoModRule { guild_id, rule_id, .. } => (OpKind::SaveAutoModRule, Some(rule_id.unwrap_or(*guild_id))),
            C::DeleteAutoModRule { rule_id, .. } => (OpKind::DeleteAutoModRule, Some(*rule_id)),
            C::ActionJoinRequest { request_id, .. } => (OpKind::ActionJoinRequest, Some(*request_id)),
            C::SearchMembers { guild_id, .. } => (OpKind::SearchMembers, Some(*guild_id)),
        };
        AccountOp { kind, target }
    }

    /// A copy to retry after the 2FA re-check, for the actions Discord may gate (FEATURES_NOTES
    /// §0.2); None = a 60003 answer stays an error.
    pub(super) fn mfa_retry(&self) -> Option<AccountCommand> {
        use AccountCommand as C;
        Some(match self {
            C::LogoutSessions { id_hashes } => C::LogoutSessions { id_hashes: id_hashes.clone() },
            C::RevokeAuthorizedApp { token_id } => C::RevokeAuthorizedApp { token_id: *token_id },
            C::UpdateUsername { username, password } => C::UpdateUsername { username: username.clone(), password: password.clone() },
            C::ChangePassword { password, new_password } => C::ChangePassword { password: password.clone(), new_password: new_password.clone() },
            C::RequestEmailCode => C::RequestEmailCode,
            C::ResendVerification => C::ResendVerification,
            C::ChangeEmail { email, code } => C::ChangeEmail { email: email.clone(), code: code.clone() },
            C::RequestPhoneCode { phone } => C::RequestPhoneCode { phone: phone.clone() },
            C::SetPhone { phone, code } => C::SetPhone { phone: phone.clone(), code: code.clone() },
            C::RemovePhone => C::RemovePhone,
            C::DisableTotp => C::DisableTotp,
            C::SetSmsMfa { enable, password } => C::SetSmsMfa { enable: *enable, password: password.clone() },
            C::DeleteSecurityKey { id } => C::DeleteSecurityKey { id: *id },
            _ => return None,
        })
    }

    /// Server management Discord also answers with 60003 in a server that requires 2FA for
    /// moderation: kicks, bans, and role, channel and server edits. Kept apart from `mfa_retry`
    /// (account security) because these are cheap to copy whole.
    pub(super) fn moderation_retry(&self) -> Option<AccountCommand> {
        use AccountCommand as C;
        matches!(
            self,
            C::KickMember { .. }
                | C::BanMember { .. }
                | C::Unban { .. }
                | C::CreateRole { .. }
                | C::UpdateRole { .. }
                | C::DeleteRole { .. }
                | C::ReorderRoles { .. }
                | C::AddMemberRole { .. }
                | C::RemoveMemberRole { .. }
                | C::CreateChannel { .. }
                | C::UpdateChannel { .. }
                | C::DeleteChannel { .. }
                | C::ReorderChannels { .. }
                | C::UploadEmoji { .. }
                | C::DeleteEmoji { .. }
                | C::UpdateEmoji { .. }
                | C::UploadSticker { .. }
                | C::UpdateSticker { .. }
                | C::DeleteSticker { .. }
                | C::SetVanity { .. }
                | C::SetWidget { .. }
                | C::CreateTemplate { .. }
                | C::SyncTemplate { .. }
                | C::DeleteTemplate { .. }
                | C::DeleteIntegration { .. }
                | C::CreateWebhook { .. }
                | C::UpdateWebhook { .. }
                | C::DeleteWebhook { .. }
                | C::SetRoleLinks { .. }
                | C::UploadSound { .. }
                | C::UpdateSound { .. }
                | C::DeleteSound { .. }
                | C::SaveAutoModRule { .. }
                | C::DeleteAutoModRule { .. }
                | C::ActionJoinRequest { .. }
                | C::DeleteInvite { .. }
                | C::SyncChannelPermissions { .. }
                | C::SetPermissionOverwrite { .. }
                | C::DeletePermissionOverwrite { .. }
                | C::UpdateGuild { .. }
                | C::TransferOwnership { .. }
                | C::DeleteGuild { .. }
                | C::SetGuildMfa { .. }
        )
        .then(|| self.clone())
    }
}

/// The 2FA re-check a gated action waits for (`AccountEvent::Mfa`).
#[derive(Debug, Clone, PartialEq)]
pub struct MfaPrompt {
    /// The waiting action (its progress entry stays `Pending`).
    pub op: AccountOp,
    /// Ways the ticket can be passed, in Discord's order.
    pub methods: Vec<crate::api::account::MfaKind>,
    /// Masked phone the SMS code went to (after `MfaSms`).
    pub sms_phone: Option<String>,
    /// The last code was wrong, or the SMS could not be sent.
    pub error: Option<String>,
    /// UI: `FinishMfa` / `MfaSms` sent, waiting (a new prompt from the backend clears it).
    pub busy: bool,
}

/// Answers to `AccountCommand`s (inside `BackendEvent::Account`). Errors are full user-facing
/// text ("Could not …: reason").
#[derive(Debug)]
pub enum AccountEvent {
    /// Every write. `Ok(Some(id))`: the created guild / channel / role, or the guild an
    /// accepted invite joined; `Ok(None)` otherwise.
    Done { op: AccountOp, result: Result<Option<Id>, String> },
    /// `Ok(None)` = invites are paused for this guild (HTTP 204).
    InviteCreated { channel_id: Id, result: Result<Option<Invite>, String> },
    InviteResolved { code: String, result: Result<Invite, String> },
    /// Answer of `ResolveTemplate`, echoing its code.
    TemplateResolved { code: String, result: Result<crate::model::TemplatePreview, String> },
    /// One page (≤ 1000, by user id); `after` echoes the request.
    BansLoaded { guild_id: Id, after: Option<Id>, result: Result<Vec<Ban>, String> },
    InvitesLoaded { guild_id: Id, result: Result<Vec<Invite>, String> },
    /// Devices (after a fetch or a logout).
    SessionsLoaded(Result<Vec<crate::model::AuthSession>, String>),
    /// Authorized Apps (after a fetch or a revoke).
    AuthorizedAppsLoaded(Result<Vec<crate::model::AuthorizedApp>, String>),
    /// Data & Privacy consents (after a fetch or a change).
    ConsentsLoaded(Result<crate::model::Consents, String>),
    /// Account Standing: `account_standing.state` (100 all good, 200 limited, 300 very
    /// limited, 400 at risk, 500 suspended).
    StandingLoaded(Result<(u16, Vec<crate::model::Violation>), String>),
    /// Security keys (after a fetch, rename or delete).
    SecurityKeysLoaded(Result<Vec<crate::api::account::SecurityKey>, String>),
    /// Backup codes to show once (`EnableTotp`, `ViewBackupCodes`); `op` as in `Done`.
    BackupCodes { op: AccountOp, result: Result<Vec<crate::api::account::BackupCode>, String> },
    /// View Backup Codes step 1: the nonces for step 2.
    CodesNonce { op: AccountOp, result: Result<crate::api::account::CodesNonce, String> },
    /// Some: an action waits for the 2FA re-check (show / update the prompt); None: close it.
    Mfa(Option<MfaPrompt>),
    /// `FetchGuildProfile`; `Ok(None)` = the server keeps its profile private (403 / 404).
    GuildProfileLoaded { guild_id: Id, result: Result<Option<crate::model::GuildProfile>, String> },
    /// `FetchMemberVerification`.
    VerificationLoaded { guild_id: Id, result: Result<crate::model::MemberVerification, String> },
    /// `FetchGuildConfig`.
    GuildConfigLoaded { guild_id: Id, result: Result<crate::model::GuildConfig, String> },
    /// A join needs a captcha: the user solves it (`captcha::offer`) and `retry` goes out again
    /// as `JoinWithCaptcha`. The join's progress entry stays `Pending` meanwhile.
    JoinCaptcha { op: AccountOp, challenge: CaptchaChallenge, retry: Box<AccountCommand> },
    /// The join answer carried the server's Welcome screen: the state keeps it until the UI
    /// opens that server (`AccountState::take_join_screen`).
    Joined { guild_id: Id, welcome: Box<crate::api::community::WelcomeScreen> },
    /// The server just joined wants its rules accepted first (`show_verification_form`).
    RulesFirst { guild_id: Id },
    /// `FetchServerExtra`.
    ServerExtra { guild_id: Id, kind: ExtraKind, result: Result<Extra, String> },
}

/// Answer of an account write: `Done` keyed by `op`, the error prefixed with `what`.
fn done(op: AccountOp, what: &'static str) -> impl FnOnce(Result<(), String>) -> Option<BackendEvent> {
    move |r| Some(BackendEvent::Account(AccountEvent::Done { op, result: r.map(|()| None).map_err(|e| format!("{what}: {e}")) }))
}

/// `done` for writes that create something (or join a guild): `Done(Ok(Some(id)))`.
fn created(op: AccountOp, what: &'static str) -> impl FnOnce(Result<Id, String>) -> Option<BackendEvent> {
    move |r| Some(BackendEvent::Account(AccountEvent::Done { op, result: r.map(Some).map_err(|e| format!("{what}: {e}")) }))
}

/// A request that rotates the login token (password, authenticator app): the gateway holds a
/// 4004 and REST ignores old-token 401s meanwhile, then `TokenSwap` puts the new token in place.
fn rotate<T: Send + 'static, F>(
    session: &mut Option<Session>,
    sink: &EventSink,
    call: impl FnOnce(Arc<ApiClient>) -> F + Send + 'static,
    report: impl FnOnce(Result<T, String>) -> Option<BackendEvent> + Send + 'static,
) where
    F: Future<Output = Result<(Token, T), ApiError>> + Send + 'static,
{
    let Some(swap) = session.as_ref().map(|s| s.token_swap(sink)) else {
        if let Some(e) = report(Err("Not connected".into())) {
            sink.send(e);
        }
        return;
    };
    rest(
        session,
        sink,
        move |api| async move {
            let _ = swap.gateway.send(GatewayCommand::ExpectToken);
            let (token, value) = {
                let _rotating = api.rotation();
                let (token, value) = call(api.clone()).await?;
                // Before the guard goes: an old-token 401 must still not count as a logout.
                api.set_token(&token);
                (token, value)
            };
            swap.apply(api, token).await;
            Ok(value)
        },
        report,
    );
}

/// `Command::Account`: every request goes through `rest` (answers + 401 handling); the calls
/// live in `api/account.rs` (settings proto, profile, password and 2FA) and
/// `api/guild_admin.rs` (guilds, channels, roles, members, emoji, invites, notification
/// settings). `finish`: this command is the retry of a gated one, after this re-check.
pub(super) fn handle_account(cmd: AccountCommand, session: &mut Option<Session>, sink: &EventSink, finish: Option<MfaFinish>) {
    let op = cmd.op();
    if let Some(s) = session.as_mut() {
        s.gate = cmd.mfa_retry().or_else(|| cmd.moderation_retry()).map(|retry| Gate { op, retry: Retry::Account(Box::new(retry)), finish });
    }
    handle_account_cmd(cmd, op, session, sink);
    // Every arm spawns at most once; nothing may inherit this command's gate.
    if let Some(s) = session.as_mut() {
        s.gate = None;
    }
}

fn handle_account_cmd(cmd: AccountCommand, op: AccountOp, session: &mut Option<Session>, sink: &EventSink) {
    use AccountCommand as C;
    let ev = BackendEvent::Account;
    match cmd {
        // The UI sends the op 3 (`ChatCommand::SetStatus`) just before this.
        C::SetPersistentStatus { status } => {
            rest(session, sink, move |api| async move { api.save_status(status).await }, done(op, "Could not save your status"))
        }
        C::SetCustomStatus { text, emoji, expires_at_ms } => rest(
            session,
            sink,
            move |api| async move { api.save_custom_status(text.as_deref(), emoji.as_ref(), expires_at_ms).await },
            done(op, "Could not save your custom status"),
        ),
        C::SetGuildFolders { folders } => rest(
            session,
            sink,
            move |api| async move { api.save_guild_folders(&folders).await },
            done(op, "Could not save the server list"),
        ),
        C::SetSetting { top, values } => {
            rest(session, sink, move |api| async move { api.save_settings(top, &values).await }, done(op, "Could not save the setting"));
        }
        C::FetchSessions => rest(session, sink, |api| async move { api.auth_sessions().await }, move |r| {
            Some(ev(AccountEvent::SessionsLoaded(r.map_err(|e| format!("Could not load your devices: {e}")))))
        }),
        C::LogoutSessions { id_hashes } => rest(
            session,
            sink,
            move |api| async move {
                api.logout_sessions(&id_hashes).await?;
                api.auth_sessions().await
            },
            move |r| Some(ev(AccountEvent::SessionsLoaded(r.map_err(|e| format!("Could not log out the device: {e}"))))),
        ),
        C::FetchAuthorizedApps => rest(session, sink, |api| async move { api.authorized_apps().await }, move |r| {
            Some(ev(AccountEvent::AuthorizedAppsLoaded(r.map_err(|e| format!("Could not load your authorized apps: {e}")))))
        }),
        C::RevokeAuthorizedApp { token_id } => rest(
            session,
            sink,
            move |api| async move {
                api.revoke_authorized_app(token_id).await?;
                api.authorized_apps().await
            },
            move |r| Some(ev(AccountEvent::AuthorizedAppsLoaded(r.map_err(|e| format!("Could not deauthorize the app: {e}"))))),
        ),
        C::FetchStanding => rest(session, sink, |api| async move { api.account_standing().await }, move |r| {
            Some(ev(AccountEvent::StandingLoaded(r.map_err(|e| format!("Could not load your account standing: {e}")))))
        }),
        C::FetchConsents => rest(session, sink, |api| async move { api.consents().await }, move |r| {
            Some(ev(AccountEvent::ConsentsLoaded(r.map_err(|e| format!("Could not load your privacy settings: {e}")))))
        }),
        C::SetConsents { grant, revoke } => rest(
            session,
            sink,
            move |api| async move {
                api.set_consents(&grant, &revoke).await?;
                api.consents().await
            },
            move |r| Some(ev(AccountEvent::ConsentsLoaded(r.map_err(|e| format!("Could not save your privacy settings: {e}"))))),
        ),
        C::UpdateGlobalName { name } => rest(
            session,
            sink,
            move |api| async move { api.set_global_name(name.as_deref()).await },
            done(op, "Could not change your display name"),
        ),
        C::UpdateAvatar { path } => {
            rest(session, sink, move |api| async move { api.set_avatar(path).await }, done(op, "Could not change your avatar"));
        }
        C::UpdateBanner { path } => {
            rest(session, sink, move |api| async move { api.set_banner(path).await }, done(op, "Could not change your banner"));
        }
        C::UpdateBio { bio } => {
            rest(session, sink, move |api| async move { api.set_bio(&bio).await }, done(op, "Could not save your About Me"));
        }
        C::UpdatePronouns { pronouns } => {
            rest(session, sink, move |api| async move { api.set_pronouns(&pronouns).await }, done(op, "Could not save your pronouns"));
        }
        C::UpdateAccentColor { color } => rest(
            session,
            sink,
            move |api| async move { api.set_accent_color(color).await },
            done(op, "Could not save your banner colour"),
        ),
        C::SetServerProfile { guild_id, patch } => rest(session, sink, move |api| async move { api.set_server_profile(guild_id, patch).await }, done(op, "Could not save your server profile")),
        C::SetServerTag { guild_id } => rest(session, sink, move |api| async move { api.set_server_tag(guild_id).await }, done(op, "Could not change your server tag")),
        C::UpdateCosmetics { patch } => {
            rest(session, sink, move |api| async move { api.update_cosmetics(&patch).await }, done(op, "Could not update your profile"));
        }
        C::RequestEmailCode => rest(session, sink, move |api| async move { api.request_email_code().await }, done(op, "Could not send the code")),
        C::ResendVerification => rest(session, sink, move |api| async move { api.resend_verification().await }, done(op, "Could not send the email")),
        C::ChangeEmail { email, code } => rest(session, sink, move |api| async move { api.change_email(&email, &code).await }, done(op, "Could not change your email")),
        C::RequestPhoneCode { phone } => rest(session, sink, move |api| async move { api.request_phone_code(&phone).await }, done(op, "Could not send the code")),
        C::SetPhone { phone, code } => rest(session, sink, move |api| async move { api.set_phone(&phone, &code).await }, done(op, "Could not save your phone number")),
        C::RemovePhone => rest(session, sink, move |api| async move { api.remove_phone().await }, done(op, "Could not remove your phone number")),
        C::RequestDataExport => rest(session, sink, move |api| async move { api.request_data_export().await }, done(op, "Could not request your data")),
        C::UpdateUsername { username, password } => rest(
            session,
            sink,
            move |api| async move { api.set_username(&username, &password).await },
            done(op, "Could not change your username"),
        ),
        C::ChangePassword { password, new_password } => rotate(
            session,
            sink,
            move |api| async move { Ok((api.change_password(&password, &new_password).await?, ())) },
            done(op, "Could not change your password"),
        ),
        C::CheckTotpPassword { password } => {
            rest(session, sink, move |api| async move { api.totp_check_password(&password).await }, done(op, "Could not enable the authenticator app"));
        }
        C::EnableTotp { password, secret, code } => rotate(
            session,
            sink,
            move |api| async move { api.enable_totp(&password, &secret, &code).await },
            move |r| Some(ev(AccountEvent::BackupCodes { op, result: r.map_err(|e| format!("Could not enable the authenticator app: {e}")) })),
        ),
        C::DisableTotp => rotate(
            session,
            sink,
            |api| async move { Ok((api.disable_totp().await?, ())) },
            done(op, "Could not remove the authenticator app"),
        ),
        C::SetSmsMfa { enable, password } => rest(
            session,
            sink,
            move |api| async move { api.set_sms_mfa(enable, &password).await },
            done(op, if enable { "Could not turn on SMS authentication" } else { "Could not remove SMS authentication" }),
        ),
        C::FetchSecurityKeys => rest(session, sink, |api| async move { api.security_keys().await }, move |r| {
            Some(ev(AccountEvent::SecurityKeysLoaded(r.map_err(|e| format!("Could not load your security keys: {e}")))))
        }),
        C::RenameSecurityKey { id, name } => rest(
            session,
            sink,
            move |api| async move {
                api.rename_security_key(id, &name).await?;
                api.security_keys().await
            },
            move |r| Some(ev(AccountEvent::SecurityKeysLoaded(r.map_err(|e| format!("Could not rename the key: {e}"))))),
        ),
        C::DeleteSecurityKey { id } => rest(
            session,
            sink,
            move |api| async move {
                api.delete_security_key(id).await?;
                api.security_keys().await
            },
            move |r| Some(ev(AccountEvent::SecurityKeysLoaded(r.map_err(|e| format!("Could not remove the key: {e}"))))),
        ),
        C::BackupCodesChallenge { password } => rest(
            session,
            sink,
            move |api| async move { api.backup_codes_challenge(&password).await },
            move |r| Some(ev(AccountEvent::CodesNonce { op, result: r.map_err(|e| format!("Could not send the key: {e}")) })),
        ),
        C::ViewBackupCodes { key, nonce, regenerate } => rest(
            session,
            sink,
            move |api| async move { api.backup_codes(&key, &nonce, regenerate).await },
            move |r| Some(ev(AccountEvent::BackupCodes { op, result: r.map_err(|e| format!("Could not load your backup codes: {e}")) })),
        ),
        C::FinishMfa { kind, code } => {
            let pending = session.as_ref().and_then(|s| mfa_slot(&s.mfa).take());
            match pending {
                Some(p) => {
                    let finish = Some((p.ticket, p.methods, kind, code, p.at));
                    match p.cmd {
                        Retry::Account(c) => handle_account(*c, session, sink, finish),
                        Retry::Community(c) => handle_community(c, session, sink, finish),
                    }
                }
                None => {
                    sink.send(mfa_prompt(None));
                    sink.send(BackendEvent::ActionFailed("That two-factor check expired. Try the action again.".into()));
                }
            }
        }
        C::MfaSms => {
            let pending = session.as_ref().and_then(|s| mfa_slot(&s.mfa).as_ref().map(|p| (p.ticket.clone(), p.methods.clone(), p.op)));
            let Some((ticket, methods, gated)) = pending else { return sink.send(mfa_prompt(None)) };
            rest(session, sink, move |api| async move { api.mfa_send_sms(&ticket).await }, move |r| {
                let (sms_phone, error) = match r {
                    Ok(phone) => (Some(phone), None),
                    Err(e) => (None, Some(format!("Could not send the code: {e}"))),
                };
                Some(mfa_prompt(Some(MfaPrompt { op: gated, methods, sms_phone, error, busy: false })))
            });
        }
        C::CancelMfa => {
            if let Some(s) = session.as_ref() {
                mfa_slot(&s.mfa).take();
            }
        }
        C::CreateGuild { name, icon } => {
            rest(session, sink, move |api| async move { api.create_guild(&name, icon).await }, created(op, "Could not create the server"));
        }
        C::CreateGuildFromTemplate { code, name, icon } => {
            rest(session, sink, move |api| async move { api.create_guild_from_template(&code, &name, icon).await }, created(op, "Could not create the server"));
        }
        C::ResolveTemplate { code } => {
            let c = code.clone();
            rest(session, sink, move |api| async move { api.resolve_template(&c).await }, move |result| {
                Some(ev(AccountEvent::TemplateResolved { code, result }))
            });
        }
        C::LeaveGuild { guild_id } => {
            rest(session, sink, move |api| async move { api.leave_guild(guild_id).await }, done(op, "Could not leave the server"));
        }
        C::UpdateGuild { guild_id, patch } => rest(
            session,
            sink,
            move |api| async move { api.update_guild(guild_id, patch).await },
            done(op, "Could not save the server settings"),
        ),
        C::TransferOwnership { guild_id, user_id } => rest(
            session,
            sink,
            move |api| async move { api.transfer_ownership(guild_id, user_id).await },
            done(op, "Could not transfer the server"),
        ),
        C::DeleteGuild { guild_id } => {
            rest(session, sink, move |api| async move { api.delete_guild(guild_id).await }, done(op, "Could not delete the server"));
        }
        C::SetGuildMfa { guild_id, level } => rest(
            session,
            sink,
            move |api| async move { api.set_guild_mfa(guild_id, level).await },
            done(op, "Could not change the two-factor requirement"),
        ),
        C::CreateChannel { guild_id, name, kind, parent_id } => rest(
            session,
            sink,
            move |api| async move { api.create_channel(guild_id, &name, kind, parent_id).await },
            created(op, "Could not create the channel"),
        ),
        C::UpdateChannel { channel_id, patch } => rest(
            session,
            sink,
            move |api| async move { api.update_channel(channel_id, &patch).await },
            done(op, "Could not save the channel"),
        ),
        C::DeleteChannel { channel_id } => {
            rest(session, sink, move |api| async move { api.delete_channel(channel_id).await }, done(op, "Could not delete the channel"));
        }
        C::SyncChannelPermissions { channel_id, overwrites } => rest(
            session,
            sink,
            move |api| async move { api.sync_channel_permissions(channel_id, &overwrites).await },
            done(op, "Could not sync the permissions"),
        ),
        C::ReorderChannels { guild_id, positions } => rest(
            session,
            sink,
            move |api| async move { api.reorder_channels(guild_id, &positions).await },
            done(op, "Could not move the channels"),
        ),
        C::SetPermissionOverwrite { channel_id, overwrite } => rest(
            session,
            sink,
            move |api| async move { api.set_overwrite(channel_id, &overwrite).await },
            done(op, "Could not save the permissions"),
        ),
        C::DeletePermissionOverwrite { channel_id, target_id } => rest(
            session,
            sink,
            move |api| async move { api.delete_overwrite(channel_id, target_id).await },
            done(op, "Could not remove the permissions"),
        ),
        C::CreateRole { guild_id, role } => {
            rest(session, sink, move |api| async move { api.create_role(guild_id, &role).await }, created(op, "Could not create the role"));
        }
        C::UpdateRole { guild_id, role_id, patch } => rest(
            session,
            sink,
            move |api| async move { api.update_role(guild_id, role_id, &patch).await },
            done(op, "Could not save the role"),
        ),
        C::DeleteRole { guild_id, role_id } => {
            rest(session, sink, move |api| async move { api.delete_role(guild_id, role_id).await }, done(op, "Could not delete the role"));
        }
        C::ReorderRoles { guild_id, positions } => rest(
            session,
            sink,
            move |api| async move { api.reorder_roles(guild_id, &positions).await },
            done(op, "Could not move the roles"),
        ),
        C::AddMemberRole { guild_id, user_id, role_id } => rest(
            session,
            sink,
            move |api| async move { api.member_role(guild_id, user_id, role_id, true).await },
            done(op, "Could not add the role"),
        ),
        C::RemoveMemberRole { guild_id, user_id, role_id } => rest(
            session,
            sink,
            move |api| async move { api.member_role(guild_id, user_id, role_id, false).await },
            done(op, "Could not remove the role"),
        ),
        C::SetMyNick { guild_id, nick } => rest(
            session,
            sink,
            move |api| async move { api.set_nick(guild_id, None, nick.as_deref()).await },
            done(op, "Could not change your nickname"),
        ),
        C::SetNick { guild_id, user_id, nick } => rest(
            session,
            sink,
            move |api| async move { api.set_nick(guild_id, Some(user_id), nick.as_deref()).await },
            done(op, "Could not change the nickname"),
        ),
        C::KickMember { guild_id, user_id, reason } => rest(
            session,
            sink,
            move |api| async move { api.kick(guild_id, user_id, reason.as_deref()).await },
            done(op, "Could not kick the member"),
        ),
        C::BanMember { guild_id, user_id, reason, delete_message_seconds } => rest(
            session,
            sink,
            move |api| async move { api.ban(guild_id, user_id, reason.as_deref(), delete_message_seconds).await },
            done(op, "Could not ban the member"),
        ),
        C::Unban { guild_id, user_id } => {
            rest(session, sink, move |api| async move { api.unban(guild_id, user_id).await }, done(op, "Could not revoke the ban"));
        }
        C::SearchMembers { guild_id, query } => rest(session, sink, move |api| async move { api.search_members(guild_id, query).await.map(crate::api::guild_admin::Extra::Members) }, move |r| {
            let result = r.map_err(|e| format!("Could not load the members: {e}"));
            Some(ev(AccountEvent::ServerExtra { guild_id, kind: ExtraKind::Members, result }))
        }),
        C::FetchBans { guild_id, after } => {
            rest(session, sink, move |api| async move { api.bans(guild_id, after).await }, move |result| {
                Some(ev(AccountEvent::BansLoaded { guild_id, after, result }))
            });
        }
        C::UploadEmoji { guild_id, name, path } => rest(
            session,
            sink,
            move |api| async move { api.upload_emoji(guild_id, &name, path).await },
            done(op, "Could not upload the emoji"),
        ),
        C::DeleteEmoji { guild_id, emoji_id } => {
            rest(session, sink, move |api| async move { api.delete_emoji(guild_id, emoji_id).await }, done(op, "Could not delete the emoji"));
        }
        C::UpdateEmoji { guild_id, emoji_id, name, roles } => rest(
            session,
            sink,
            move |api| async move { api.update_emoji(guild_id, emoji_id, &name, &roles).await },
            done(op, "Could not save the emoji"),
        ),
        C::CreateInvite { channel_id, max_age, max_uses, temporary } => rest(
            session,
            sink,
            move |api| async move { api.create_invite(channel_id, max_age, max_uses, temporary).await },
            move |r| Some(ev(AccountEvent::InviteCreated { channel_id, result: r.map_err(|e| format!("Could not create the invite: {e}")) })),
        ),
        C::CreateRoleInvite { channel_id, max_age, max_uses, temporary, role_ids } => rest(
            session,
            sink,
            move |api| async move { api.create_invite_with_roles(channel_id, max_age, max_uses, temporary, &role_ids).await },
            move |r| Some(ev(AccountEvent::InviteCreated { channel_id, result: r.map_err(|e| format!("Could not create the invite: {e}")) })),
        ),
        C::ResolveInvite { code } => {
            let c = code.clone();
            rest(session, sink, move |api| async move { api.resolve_invite(&c).await }, move |result| {
                Some(ev(AccountEvent::InviteResolved { code, result }))
            });
        }
        c @ (C::AcceptInvite { .. } | C::JoinGuild { .. }) => join(c, None, session, sink),
        C::JoinWithCaptcha { retry, key, challenge } => join(*retry, Some(challenge.answer(key)), session, sink),
        C::CancelJoinCaptcha { op: joining, unavailable } => {
            let why = if unavailable { "Rustcord couldn't show the captcha. Join in the official app instead." } else { "The captcha wasn't finished, so you didn't join." };
            sink.send(ev(AccountEvent::Done { op: joining, result: Err(why.into()) }));
        }
        C::DeleteInvite { code } => {
            rest(session, sink, move |api| async move { api.delete_invite(&code).await }, done(op, "Could not delete the invite"));
        }
        C::FetchGuildInvites { guild_id } => {
            rest(session, sink, move |api| async move { api.guild_invites(guild_id).await }, move |result| {
                Some(ev(AccountEvent::InvitesLoaded { guild_id, result }))
            });
        }
        C::UpdateGuildNotifications { guild_id, patch } => rest(
            session,
            sink,
            move |api| async move { api.update_notifications(guild_id, None, &patch).await },
            done(op, "Could not save the notification settings"),
        ),
        C::UpdateChannelOverride { guild_id, channel_id, patch } => rest(
            session,
            sink,
            move |api| async move { api.update_notifications(guild_id, Some(channel_id), &patch).await },
            done(op, "Could not save the notification settings"),
        ),
        C::FetchVoiceRegions => rest(session, sink, move |api| async move { api.voice_regions().await }, done(op, "Could not load the voice regions")),
        C::FetchEmailSettings => rest(session, sink, move |api| async move { api.email_settings().await }, done(op, "Could not load the email settings")),
        C::SetEmailSettings { changes } => rest(session, sink, move |api| async move { api.set_email_settings(&changes).await }, done(op, "Could not save the email settings")),
        C::FetchGuildProfile { guild_id } => rest(session, sink, move |api| async move { api.guild_profile(guild_id).await }, move |result| {
            Some(ev(AccountEvent::GuildProfileLoaded { guild_id, result }))
        }),
        C::FetchMemberVerification { guild_id } => rest(session, sink, move |api| async move { api.member_verification(guild_id).await }, move |result| {
            Some(ev(AccountEvent::VerificationLoaded { guild_id, result }))
        }),
        C::FetchGuildConfig { guild_id } => rest(session, sink, move |api| async move { api.guild_config(guild_id).await }, move |r| {
            let result = r.map_err(|e| format!("Could not load the server settings: {e}"));
            Some(ev(AccountEvent::GuildConfigLoaded { guild_id, result }))
        }),
        C::FetchServerExtra { guild_id, kind } => rest(session, sink, move |api| async move { api.server_extra(guild_id, kind).await }, move |r| {
            let result = r.map_err(|e| format!("Could not load this page: {e}"));
            Some(ev(AccountEvent::ServerExtra { guild_id, kind, result }))
        }),
        C::UploadSticker { guild_id, name, description, tags, path } => rest(
            session,
            sink,
            move |api| async move { api.upload_sticker(guild_id, &name, &description, &tags, path).await },
            done(op, "Could not upload the sticker"),
        ),
        C::UpdateSticker { guild_id, sticker_id, name, description, tags } => rest(
            session,
            sink,
            move |api| async move { api.update_sticker(guild_id, sticker_id, &name, &description, &tags).await },
            done(op, "Could not save the sticker"),
        ),
        C::DeleteSticker { guild_id, sticker_id } => {
            rest(session, sink, move |api| async move { api.delete_sticker(guild_id, sticker_id).await }, done(op, "Could not delete the sticker"));
        }
        C::SetVanity { guild_id, code } => rest(
            session,
            sink,
            move |api| async move { api.set_vanity(guild_id, code.as_deref()).await },
            done(op, "Could not save the invite link"),
        ),
        C::SetWidget { guild_id, enabled, channel_id } => rest(
            session,
            sink,
            move |api| async move { api.set_widget(guild_id, enabled, channel_id).await },
            done(op, "Could not save the widget"),
        ),
        C::CreateTemplate { guild_id, name, description } => rest(
            session,
            sink,
            move |api| async move { api.create_template(guild_id, &name, &description).await },
            done(op, "Could not make the template"),
        ),
        C::SyncTemplate { guild_id, code } => rest(
            session,
            sink,
            move |api| async move { api.sync_template(guild_id, &code).await },
            done(op, "Could not sync the template"),
        ),
        C::DeleteTemplate { guild_id, code } => rest(
            session,
            sink,
            move |api| async move { api.delete_template(guild_id, &code).await },
            done(op, "Could not delete the template"),
        ),
        C::DeleteIntegration { guild_id, integration_id } => rest(
            session,
            sink,
            move |api| async move { api.delete_integration(guild_id, integration_id).await },
            done(op, "Could not remove the integration"),
        ),
        C::CreateWebhook { channel_id, name, avatar } => rest(
            session,
            sink,
            move |api| async move { api.create_webhook(channel_id, &name, avatar).await },
            done(op, "Could not create the webhook"),
        ),
        C::UpdateWebhook { webhook_id, name, channel_id, avatar } => rest(
            session,
            sink,
            move |api| async move { api.update_webhook(webhook_id, &name, channel_id, avatar).await },
            done(op, "Could not save the webhook"),
        ),
        C::DeleteWebhook { webhook_id } => {
            rest(session, sink, move |api| async move { api.delete_webhook(webhook_id).await }, done(op, "Could not delete the webhook"));
        }
        C::SetRoleLinks { guild_id, role_id, body } => rest(
            session,
            sink,
            move |api| async move { api.set_role_links(guild_id, role_id, body).await },
            done(op, "Could not save the role's links"),
        ),
        C::UploadSound { guild_id, name, path, volume, emoji } => rest(
            session,
            sink,
            move |api| async move { api.upload_sound(guild_id, &name, path, volume, emoji.as_deref()).await },
            done(op, "Could not upload the sound"),
        ),
        C::UpdateSound { guild_id, sound_id, name, volume, emoji } => rest(
            session,
            sink,
            move |api| async move { api.update_sound(guild_id, sound_id, &name, volume, emoji.as_ref().map(|e| e.as_deref())).await },
            done(op, "Could not save the sound"),
        ),
        C::DeleteSound { guild_id, sound_id } => {
            rest(session, sink, move |api| async move { api.delete_sound(guild_id, sound_id).await }, done(op, "Could not delete the sound"));
        }
        C::SaveAutoModRule { guild_id, rule_id, body } => {
            rest(session, sink, move |api| async move { api.save_automod_rule(guild_id, rule_id, body).await }, done(op, "Could not save the rule"));
        }
        C::DeleteAutoModRule { guild_id, rule_id } => {
            rest(session, sink, move |api| async move { api.delete_automod_rule(guild_id, rule_id).await }, done(op, "Could not delete the rule"));
        }
        C::ActionJoinRequest { guild_id, request_id, approve, reason } => rest(
            session,
            sink,
            move |api| async move { api.action_join_application(guild_id, request_id, approve, reason.as_deref()).await },
            done(op, if approve { "Could not approve the application" } else { "Could not decline the application" }),
        ),
        C::SubmitJoinRequest { guild_id, version, form_fields } => rest(
            session,
            sink,
            move |api| async move { api.submit_join_request(guild_id, version, form_fields).await },
            move |r| {
                let result = r.map(|status| (status == "APPROVED").then_some(guild_id)).map_err(|e| format!("Could not send the application: {e}"));
                Some(ev(AccountEvent::Done { op, result }))
            },
        ),
    }
}

/// A join (`AcceptInvite`, `JoinGuild`), with Discord's captcha answer when it asked for one. Its
/// answer is `Done`, or `JoinCaptcha` (the same join again once the user has solved it).
fn join(cmd: AccountCommand, answer: Option<CaptchaAnswer>, session: &mut Option<Session>, sink: &EventSink) {
    let op = cmd.op();
    let (retry, events) = (cmd.clone(), sink.clone());
    rest(
        session,
        sink,
        move |api| async move {
            match cmd {
                AccountCommand::AcceptInvite { code, guild_id, channel_id, channel_type } => api.accept_invite(&code, guild_id, channel_id, channel_type, answer.as_ref()).await,
                AccountCommand::JoinGuild { guild_id } => api.join_guild(guild_id, answer.as_ref()).await,
                _ => Err(ApiError::Decode("not a join".into())),
            }
        },
        move |r| {
            let ev = match r {
                Ok(Join::Joined { guild_id, rules_first, welcome }) => {
                    if let Some(welcome) = welcome {
                        events.send(BackendEvent::Account(AccountEvent::Joined { guild_id, welcome }));
                    }
                    if rules_first {
                        events.send(BackendEvent::Account(AccountEvent::RulesFirst { guild_id }));
                    }
                    AccountEvent::Done { op, result: Ok(Some(guild_id)) }
                }
                Ok(Join::Captcha(challenge)) => AccountEvent::JoinCaptcha { op, challenge, retry: Box::new(retry) },
                Err(e) => AccountEvent::Done { op, result: Err(format!("Could not join the server: {e}")) },
            };
            Some(BackendEvent::Account(ev))
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_join_answers_offline_and_a_given_up_captcha_fails_its_join() {
        let (tx, rx) = mpsc::channel();
        let sink = EventSink::new(tx, egui::Context::default());
        let mut session = None;
        let join = AccountCommand::JoinGuild { guild_id: Id(7) };
        let accept = AccountCommand::AcceptInvite { code: "abc".into(), guild_id: None, channel_id: None, channel_type: None };
        let (join_op, accept_op) = (join.op(), accept.op());
        handle_account(join.clone(), &mut session, &sink, None);
        handle_account(accept, &mut session, &sink, None);
        // The answered retry of a join keeps that join's op.
        let challenge = CaptchaChallenge { sitekey: "k".into(), rqdata: None, rqtoken: None, session_id: None };
        handle_account(AccountCommand::JoinWithCaptcha { retry: Box::new(join), key: Secret::new("t".into()), challenge }, &mut session, &sink, None);
        handle_account(AccountCommand::CancelJoinCaptcha { op: join_op, unavailable: false }, &mut session, &sink, None);
        handle_account(AccountCommand::CancelJoinCaptcha { op: accept_op, unavailable: true }, &mut session, &sink, None);
        let evs: Vec<BackendEvent> = rx.try_iter().collect();
        let done = |i: usize| match &evs[i] {
            BackendEvent::Account(AccountEvent::Done { op, result: Err(e) }) => (*op, e.clone()),
            other => panic!("{other:?}"),
        };
        assert_eq!(evs.len(), 5);
        assert_eq!(done(0).0, join_op);
        assert!(done(0).1.starts_with("Could not join the server"));
        assert_eq!(done(1).0, accept_op);
        assert_eq!(done(2).0, join_op, "the retry is the same join");
        assert_eq!((done(3).0, done(3).1.contains("wasn't finished")), (join_op, true));
        assert_eq!((done(4).0, done(4).1.contains("official app")), (accept_op, true));
    }

    #[test]
    fn moderation_and_server_edits_keep_a_retry_copy_and_reads_do_not() {
        let (g, u) = (Id(1), Id(2));
        for c in [
            AccountCommand::KickMember { guild_id: g, user_id: u, reason: None },
            AccountCommand::BanMember { guild_id: g, user_id: u, reason: None, delete_message_seconds: 0 },
            AccountCommand::Unban { guild_id: g, user_id: u },
            AccountCommand::UpdateRole { guild_id: g, role_id: u, patch: RolePatch::default() },
            AccountCommand::DeleteRole { guild_id: g, role_id: u },
            AccountCommand::UpdateChannel { channel_id: u, patch: ChannelPatch::default() },
            AccountCommand::DeleteChannel { channel_id: u },
            AccountCommand::UpdateGuild { guild_id: g, patch: GuildPatch::default() },
            AccountCommand::TransferOwnership { guild_id: g, user_id: u },
            AccountCommand::DeleteGuild { guild_id: g },
            AccountCommand::SetGuildMfa { guild_id: g, level: 1 },
            AccountCommand::ReorderChannels { guild_id: g, positions: Vec::new() },
            AccountCommand::UploadEmoji { guild_id: g, name: "a".into(), path: PathBuf::new() },
            AccountCommand::DeleteEmoji { guild_id: g, emoji_id: u },
            AccountCommand::SetVanity { guild_id: g, code: None },
            AccountCommand::SetWidget { guild_id: g, enabled: false, channel_id: None },
            AccountCommand::CreateTemplate { guild_id: g, name: "a".into(), description: String::new() },
            AccountCommand::SyncTemplate { guild_id: g, code: "a".into() },
            AccountCommand::DeleteTemplate { guild_id: g, code: "a".into() },
            AccountCommand::DeleteIntegration { guild_id: g, integration_id: u },
            AccountCommand::CreateWebhook { channel_id: u, name: "a".into(), avatar: None },
            AccountCommand::UpdateWebhook { webhook_id: u, name: "a".into(), channel_id: g, avatar: None },
            AccountCommand::DeleteWebhook { webhook_id: u },
            AccountCommand::SetRoleLinks { guild_id: g, role_id: u, body: serde_json::Value::Null },
            AccountCommand::UploadSound { guild_id: g, name: "a".into(), path: PathBuf::new(), volume: 1.0, emoji: None },
            AccountCommand::UpdateSound { guild_id: g, sound_id: u, name: "a".into(), volume: 1.0, emoji: None },
            AccountCommand::DeleteSound { guild_id: g, sound_id: u },
            AccountCommand::SaveAutoModRule { guild_id: g, rule_id: None, body: serde_json::Value::Null },
            AccountCommand::DeleteAutoModRule { guild_id: g, rule_id: u },
            AccountCommand::ActionJoinRequest { guild_id: g, request_id: u, approve: true, reason: None },
            AccountCommand::UpdateEmoji { guild_id: g, emoji_id: u, name: "a".into(), roles: Vec::new() },
            AccountCommand::DeleteInvite { code: "x".into() },
        ] {
            assert_eq!(c.moderation_retry().expect("gated").op(), c.op());
        }
        assert!(AccountCommand::FetchBans { guild_id: g, after: None }.moderation_retry().is_none());
        assert!(AccountCommand::DisableTotp.moderation_retry().is_none());
    }
}
