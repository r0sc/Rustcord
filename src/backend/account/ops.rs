//! `AccountCommand::op` (the key its answer carries) and `clone_for_mfa`.

use super::*;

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
    pub(in crate::backend) fn mfa_retry(&self) -> Option<AccountCommand> {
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
