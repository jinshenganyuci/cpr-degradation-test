//! 自动停用和登出前的只读复核。历史只记录原因码，不保存身份或凭据。
use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SkipReason {
    ReadFailed,
    SettingsChanged,
    InspectionOff,
    AccountMissing,
    EnabledChanged,
    IdentityChanged,
    RevisionUnverified,
    OutsideGroup,
}

pub(crate) fn in_group(account: &Value, config: &Value) -> bool {
    config["group_id"] == ""
        || account["group_ids"]
            .as_array()
            .is_some_and(|g| g.contains(&config["group_id"]))
}

/// CPR 替换 OAuth 身份时按用户 ID 与可选的上游账号 ID 判定。
/// 仅写回会话信息或续期也会推进凭据版本，不能只凭版本增加判定换绑。
pub(crate) fn check_target(
    current: &Value,
    original: &Value,
    config: &Value,
    enabled: bool,
) -> Result<(), SkipReason> {
    if original["account_id"]
        .as_str()
        .is_none_or(|id| id.trim().is_empty())
        || current["account_id"] != original["account_id"]
        || original["provider_id"] != "openai"
        || current["provider_id"] != original["provider_id"]
        || current["authentication_kind"] != original["authentication_kind"]
        || current["upstream_user_id"] != original["upstream_user_id"]
        || current["upstream_account_id"] != original["upstream_account_id"]
    {
        return Err(SkipReason::IdentityChanged);
    }
    if current["enabled"] != enabled {
        return Err(SkipReason::EnabledChanged);
    }
    if !in_group(current, config) {
        return Err(SkipReason::OutsideGroup);
    }
    let Some((before, now)) = original["credential_revision"]
        .as_u64()
        .zip(current["credential_revision"].as_u64())
    else {
        return Err(SkipReason::RevisionUnverified);
    };
    if before == 0 || now < before {
        return Err(SkipReason::RevisionUnverified);
    }
    if now > before
        && (original["authentication_kind"] != "oauth"
            || original["upstream_user_id"]
                .as_str()
                .is_none_or(|id| id.trim().is_empty()))
    {
        // 单靠邮箱、显示名或共享工作区 ID 不能确认同一用户。
        return Err(SkipReason::RevisionUnverified);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn account() -> Value {
        json!({"account_id":"a","provider_id":"openai","enabled":true,
            "group_ids":["g"],"authentication_kind":"oauth","credential_revision":2,
            "upstream_account_id":"workspace","upstream_user_id":"user"})
    }

    #[test]
    fn same_oauth_identity_survives_multiple_session_updates_at_both_checks() {
        let config = json!({"group_id":"g"});
        for workspace in [json!("workspace"), Value::Null] {
            let mut a = account();
            a["upstream_account_id"] = workspace;
            for enabled in [true, false] {
                let mut current = a.clone();
                current["enabled"] = json!(enabled);
                for revision in [2, 3, 6] {
                    current["credential_revision"] = json!(revision);
                    assert_eq!(check_target(&current, &a, &config, enabled), Ok(()));
                }
            }
        }
    }

    #[test]
    fn recheck_rejects_reenabled_replaced_or_moved_accounts() {
        let config = json!({"group_id":"g"});
        let a = account();
        for enabled in [true, false] {
            let mut current = a.clone();
            current["enabled"] = json!(enabled);
            current["credential_revision"] = json!(4);
            assert_eq!(
                check_target(&current, &a, &config, !enabled),
                Err(SkipReason::EnabledChanged)
            );
            for field in [
                "account_id",
                "upstream_account_id",
                "upstream_user_id",
                "authentication_kind",
                "provider_id",
            ] {
                for value in [json!("changed"), Value::Null] {
                    let mut changed = current.clone();
                    changed[field] = value;
                    assert_eq!(
                        check_target(&changed, &a, &config, enabled),
                        Err(SkipReason::IdentityChanged)
                    );
                }
            }
            current["group_ids"] = json!(["other"]);
            assert_eq!(
                check_target(&current, &a, &config, enabled),
                Err(SkipReason::OutsideGroup)
            );
        }
    }

    #[test]
    fn revision_change_cannot_use_a_workspace_or_email_as_user_identity() {
        let config = json!({"group_id":""});
        for (field, value) in [
            ("upstream_user_id", Value::Null),
            ("upstream_user_id", json!("  ")),
            ("authentication_kind", json!("api_key")),
        ] {
            let mut a = account();
            a["email"] = json!("same@example.invalid");
            a[field] = value;
            assert_eq!(check_target(&a, &a, &config, true), Ok(()));
            let mut changed = a.clone();
            changed["credential_revision"] = json!(3);
            assert_eq!(
                check_target(&changed, &a, &config, true),
                Err(SkipReason::RevisionUnverified)
            );
        }
        let a = account();
        for rev in [Value::Null, json!(1), json!(0), json!("2")] {
            let mut current = a.clone();
            current["credential_revision"] = rev;
            assert_eq!(
                check_target(&current, &a, &config, true),
                Err(SkipReason::RevisionUnverified)
            );
        }
    }
}
