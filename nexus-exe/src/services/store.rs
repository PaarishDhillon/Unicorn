//! Local SQLite cache (Phoenix §3.7d): write-through on REST/WS data,
//! hydrate servers/messages on login before REST completes
//! (stale-while-revalidate). DTOs are stored as JSON payloads so the
//! schema survives wire-shape additions. The auth token NEVER touches
//! this database (OS keychain only).

use rusqlite::{Connection, params};
use std::collections::HashMap;
use std::path::PathBuf;

use super::api::{MessageDto, ServerDetailDto};

pub fn cache_path() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Unicorn")
        .join("cache.db")
}

pub fn open() -> Result<Connection, String> {
    let path = cache_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let conn = Connection::open(&path).map_err(|e| format!("cache open: {e}"))?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS servers (
             seq INTEGER PRIMARY KEY AUTOINCREMENT,
             id TEXT UNIQUE NOT NULL,
             payload TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS channels (
             id TEXT PRIMARY KEY,
             server_id TEXT NOT NULL,
             payload TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS messages (
             id TEXT PRIMARY KEY,
             channel_id TEXT NOT NULL,
             created_at INTEGER NOT NULL,
             payload TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS idx_messages_channel
             ON messages(channel_id, created_at);
         CREATE TABLE IF NOT EXISTS read_states (
             channel_id TEXT PRIMARY KEY,
             last_read_ts INTEGER NOT NULL
         );",
    )
    .map_err(|e| format!("cache schema: {e}"))?;
    Ok(conn)
}

/// Replace the cached server/channel set with the latest REST snapshot.
pub fn cache_servers(servers: &[ServerDetailDto]) -> Result<(), String> {
    let mut conn = open()?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM servers", []).map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM channels", []).map_err(|e| e.to_string())?;
    for srv in servers {
        let payload = serde_json::to_string(srv).map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO servers(id, payload) VALUES (?1, ?2)",
            params![srv.server.id, payload],
        )
        .map_err(|e| e.to_string())?;
        for ch in &srv.channels {
            let cpayload = serde_json::to_string(ch).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT OR REPLACE INTO channels(id, server_id, payload) VALUES (?1, ?2, ?3)",
                params![ch.id, srv.server.id, cpayload],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    tx.commit().map_err(|e| e.to_string())
}

pub fn load_servers() -> Vec<ServerDetailDto> {
    let Ok(conn) = open() else {
        return Vec::new();
    };
    let Ok(mut stmt) = conn.prepare("SELECT payload FROM servers ORDER BY seq") else {
        return Vec::new();
    };
    let rows = stmt.query_map([], |row| row.get::<_, String>(0));
    let Ok(rows) = rows else {
        return Vec::new();
    };
    rows.filter_map(|r| {
        r.ok()
            .and_then(|p| serde_json::from_str::<ServerDetailDto>(&p).ok())
    })
    .collect()
}

/// Upsert messages for a channel (prunes to the newest 500 per channel).
pub fn cache_messages(messages: &[MessageDto]) -> Result<(), String> {
    if messages.is_empty() {
        return Ok(());
    }
    let mut conn = open()?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    for m in messages {
        let payload = serde_json::to_string(m).map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT OR REPLACE INTO messages(id, channel_id, created_at, payload)
             VALUES (?1, ?2, ?3, ?4)",
            params![m.id, m.channel_id, m.created_at, payload],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.execute(
        "DELETE FROM messages WHERE channel_id = ?1 AND id NOT IN (
             SELECT id FROM messages WHERE channel_id = ?1
             ORDER BY created_at DESC, rowid DESC LIMIT 500
         )",
        params![messages[0].channel_id],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

pub fn upsert_message(message: &MessageDto) -> Result<(), String> {
    cache_messages(std::slice::from_ref(message))
}

pub fn load_messages(channel_id: &str, limit: usize) -> Vec<MessageDto> {
    let Ok(conn) = open() else {
        return Vec::new();
    };
    let Ok(mut stmt) = conn.prepare(
        "SELECT payload FROM (
             SELECT payload, created_at, rowid AS rid FROM messages
             WHERE channel_id = ?1 ORDER BY created_at DESC, rid DESC LIMIT ?2
         ) ORDER BY created_at ASC, rid ASC",
    ) else {
        return Vec::new();
    };
    let rows = stmt.query_map(params![channel_id, limit as i64], |row| {
        row.get::<_, String>(0)
    });
    let Ok(rows) = rows else {
        return Vec::new();
    };
    rows.filter_map(|r| {
        r.ok()
            .and_then(|p| serde_json::from_str::<MessageDto>(&p).ok())
    })
    .collect()
}

pub fn set_read_state(channel_id: &str, ts: i64) -> Result<(), String> {
    let conn = open()?;
    conn.execute(
        "INSERT OR REPLACE INTO read_states(channel_id, last_read_ts) VALUES (?1, ?2)",
        params![channel_id, ts],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn load_read_states() -> HashMap<String, i64> {
    let mut out = HashMap::new();
    let Ok(conn) = open() else {
        return out;
    };
    let Ok(mut stmt) = conn.prepare("SELECT channel_id, last_read_ts FROM read_states") else {
        return out;
    };
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    });
    if let Ok(rows) = rows {
        for r in rows.flatten() {
            out.insert(r.0, r.1);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::api::{ChannelDto, ServerDto};

    fn tmp_conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE servers (seq INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT UNIQUE NOT NULL, payload TEXT NOT NULL);
             CREATE TABLE channels (id TEXT PRIMARY KEY, server_id TEXT NOT NULL, payload TEXT NOT NULL);
             CREATE TABLE messages (id TEXT PRIMARY KEY, channel_id TEXT NOT NULL, created_at INTEGER NOT NULL, payload TEXT NOT NULL);
             CREATE TABLE read_states (channel_id TEXT PRIMARY KEY, last_read_ts INTEGER NOT NULL);",
        )
        .unwrap();
        conn
    }

    #[test]
    fn schema_and_read_state_roundtrip() {
        let conn = tmp_conn();
        conn.execute(
            "INSERT INTO read_states(channel_id, last_read_ts) VALUES ('c1', 42)",
            [],
        )
        .unwrap();
        let v: i64 = conn
            .query_row(
                "SELECT last_read_ts FROM read_states WHERE channel_id='c1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(v, 42);
    }

    #[test]
    fn dto_json_roundtrip() {
        let srv = ServerDetailDto {
            server: ServerDto {
                id: "s1".into(),
                name: "Lounge".into(),
                icon_color: "#5865F2".into(),
                owner_id: "u1".into(),
                invite_code: "CODE".into(),
            },
            channels: vec![ChannelDto {
                id: "c1".into(),
                name: "general".into(),
                kind: "text".into(),
                topic: String::new(),
                category_id: None,
                slowmode_seconds: 0,
                is_stage: false,
                is_locked: false,
            }],
            categories: Vec::new(),
            roles: Vec::new(),
            channel_overrides: Vec::new(),
            members: Vec::new(),
            member_roles: HashMap::new(),
        };
        let json = serde_json::to_string(&srv).unwrap();
        let back: ServerDetailDto = serde_json::from_str(&json).unwrap();
        assert_eq!(back.server.id, "s1");
        assert_eq!(back.channels.len(), 1);
        assert_eq!(back.channels[0].name, "general");
    }
}
