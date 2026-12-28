//! Keep real old-role database sessions alive until the controller retires them.
use super::{Config, connect, evidence::Evidence};
use serde_json::json;
use std::{error::Error, time::Duration};
pub async fn probe(config: &Config, evidence: &Evidence) -> Result<(), Box<dyn Error>> {
    let mut existing = connect(&config.databases[0].connection.url).await?;
    let alias = config
        .alias_url
        .as_deref()
        .ok_or("Alias fixture credential required")?;
    let mut alternate = connect(alias).await?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "SET ROLE {}",
        config.original_role
    )))
    .execute(&mut alternate)
    .await?;
    evidence.report(
        "stale-ready.json",
        &json!({"old_session_live":true,"alternate_role_path_live":true}),
    )?;
    tokio::time::timeout(Duration::from_secs(90), async {
        while !config.root.join("evidence/probe-stale").is_file() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    let mut probes = Vec::new();
    let denied = sqlx::query("UPDATE public.fixture_counter SET amount=amount+100 WHERE id=$1")
        .bind(format!("{}-probe", config.record_id))
        .execute(&mut existing)
        .await
        .is_err();
    if !denied {
        return Err("Retired existing session still wrote".into());
    }
    probes.push(json!({"action":"existing-session-write","outcome":"denied","mechanism":"terminated-session"}));
    for (name, url) in [
        (
            "new-connection",
            config.databases[0].connection.url.as_str(),
        ),
        ("set-role", alias),
    ] {
        if connect(url).await.is_ok() {
            return Err("Retired credentials still connected".into());
        }
        probes.push(json!({"action":name,"outcome":"denied","mechanism":"disabled-login"}));
    }
    let text = std::fs::read(config.root.join("evidence/prepared-probes.json"))?;
    let gids: Vec<String> = serde_json::from_slice(&text)?;
    let gid = gids.first().ok_or("Prepared fixture identity missing")?;
    if !gid
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b':' | b'-' | b'_'))
    {
        return Err("Invalid fixture GID".into());
    }
    for (action, statement) in [
        (
            "prepare",
            format!(
                "BEGIN; SELECT 1; PREPARE TRANSACTION 'stale-{}'",
                config.record_id
            ),
        ),
        ("commit-prepared", format!("COMMIT PREPARED '{gid}'")),
        ("rollback-prepared", format!("ROLLBACK PREPARED '{gid}'")),
        (
            "set-role-existing-session",
            format!("SET ROLE {}", config.original_role),
        ),
    ] {
        if sqlx::raw_sql(sqlx::AssertSqlSafe(statement))
            .execute(&mut alternate)
            .await
            .is_ok()
        {
            return Err("Retired role session retained native transaction control".into());
        }
        probes.push(json!({"action":action,"outcome":"denied","mechanism":"terminated-session"}));
    }
    evidence.report("stale-probes.json", &json!(probes))?;
    Ok(())
}
