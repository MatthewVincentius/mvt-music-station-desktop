use crate::models::{Playlist, Track};
use rusqlite::{params, Connection, Result};
use std::path::Path;

pub fn init_db(db_path: &Path) -> Result<Connection> {
    if let Some(parent) = db_path.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    let conn = Connection::open(db_path)?;
    conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA foreign_keys = ON;

        CREATE TABLE IF NOT EXISTS playlists (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            description TEXT DEFAULT '',
            source TEXT DEFAULT 'local',
            external_url TEXT DEFAULT '',
            cover_url TEXT DEFAULT '',
            created_at TEXT DEFAULT (datetime('now'))
        );

        CREATE TABLE IF NOT EXISTS playlist_tracks (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            playlist_id INTEGER NOT NULL,
            track_key TEXT NOT NULL,
            source TEXT NOT NULL,
            youtube_id TEXT,
            spotify_id TEXT,
            title TEXT NOT NULL,
            artist TEXT NOT NULL,
            album TEXT DEFAULT '',
            duration_sec INTEGER DEFAULT 0,
            thumbnail TEXT DEFAULT '',
            position INTEGER DEFAULT 0,
            FOREIGN KEY (playlist_id) REFERENCES playlists(id) ON DELETE CASCADE,
            UNIQUE(playlist_id, track_key)
        );

        CREATE TABLE IF NOT EXISTS liked_tracks (
            track_key TEXT PRIMARY KEY,
            source TEXT NOT NULL,
            youtube_id TEXT,
            spotify_id TEXT,
            title TEXT NOT NULL,
            artist TEXT NOT NULL,
            album TEXT DEFAULT '',
            duration_sec INTEGER DEFAULT 0,
            thumbnail TEXT DEFAULT '',
            liked_at TEXT DEFAULT (datetime('now'))
        );

        CREATE TABLE IF NOT EXISTS play_history (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            track_key TEXT NOT NULL,
            source TEXT NOT NULL,
            youtube_id TEXT,
            spotify_id TEXT,
            title TEXT NOT NULL,
            artist TEXT NOT NULL,
            album TEXT DEFAULT '',
            duration_sec INTEGER DEFAULT 0,
            thumbnail TEXT DEFAULT '',
            played_at TEXT DEFAULT (datetime('now'))
        );

        CREATE TABLE IF NOT EXISTS app_settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS custom_lyrics (
            track_key TEXT PRIMARY KEY,
            lyrics_text TEXT NOT NULL,
            updated_at TEXT DEFAULT (datetime('now'))
        );
        ",
    )?;
    Ok(conn)
}

pub fn get_setting(conn: &Connection, key: &str) -> String {
    conn.query_row(
        "SELECT value FROM app_settings WHERE key = ?1",
        params![key],
        |r| r.get::<_, String>(0),
    )
    .unwrap_or_default()
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub fn get_custom_lyric(conn: &Connection, track_key: &str) -> Option<String> {
    conn.query_row(
        "SELECT lyrics_text FROM custom_lyrics WHERE track_key = ?1",
        params![track_key],
        |r| r.get::<_, String>(0),
    )
    .ok()
}

pub fn save_custom_lyric(conn: &Connection, track_key: &str, lyrics_text: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO custom_lyrics (track_key, lyrics_text, updated_at)
         VALUES (?1, ?2, datetime('now'))
         ON CONFLICT(track_key) DO UPDATE SET
             lyrics_text = excluded.lyrics_text,
             updated_at = datetime('now')",
        params![track_key, lyrics_text],
    )?;
    Ok(())
}

pub fn delete_custom_lyric(conn: &Connection, track_key: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM custom_lyrics WHERE track_key = ?1",
        params![track_key],
    )?;
    Ok(())
}

pub fn list_playlists(conn: &Connection) -> Result<Vec<Playlist>> {
    let mut stmt = conn.prepare(
        "SELECT p.id, p.name, p.description, p.source, p.external_url, p.cover_url,
                (SELECT COUNT(*) FROM playlist_tracks pt WHERE pt.playlist_id = p.id) AS track_count
         FROM playlists p ORDER BY p.id DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Playlist {
            id: r.get(0)?,
            name: r.get(1)?,
            description: r.get(2)?,
            source: r.get(3)?,
            external_url: r.get(4)?,
            cover_url: r.get(5)?,
            track_count: r.get(6)?,
        })
    })?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn get_playlist_by_id(conn: &Connection, id: i64) -> Result<Playlist> {
    conn.query_row(
        "SELECT p.id, p.name, p.description, p.source, p.external_url, p.cover_url,
                (SELECT COUNT(*) FROM playlist_tracks pt WHERE pt.playlist_id = p.id) AS track_count
         FROM playlists p WHERE p.id = ?1",
        params![id],
        |r| {
            Ok(Playlist {
                id: r.get(0)?,
                name: r.get(1)?,
                description: r.get(2)?,
                source: r.get(3)?,
                external_url: r.get(4)?,
                cover_url: r.get(5)?,
                track_count: r.get(6)?,
            })
        },
    )
}

pub fn list_playlist_tracks(conn: &Connection, playlist_id: i64) -> Result<Vec<Track>> {
    let mut stmt = conn.prepare(
        "SELECT track_key, source, youtube_id, spotify_id, title, artist, album, duration_sec, thumbnail
         FROM playlist_tracks WHERE playlist_id = ?1 ORDER BY position ASC, id ASC",
    )?;
    let rows = stmt.query_map(params![playlist_id], |r| {
        Ok(Track {
            track_key: r.get(0)?,
            source: r.get(1)?,
            youtube_id: r.get(2)?,
            spotify_id: r.get(3)?,
            title: r.get(4)?,
            artist: r.get(5)?,
            album: r.get(6)?,
            duration_sec: r.get(7)?,
            thumbnail: r.get(8)?,
        })
    })?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn delete_playlist(conn: &Connection, playlist_id: i64) -> Result<usize> {
    conn.execute(
        "DELETE FROM playlist_tracks WHERE playlist_id = ?1",
        params![playlist_id],
    )?;
    conn.execute("DELETE FROM playlists WHERE id = ?1", params![playlist_id])
}

pub fn rename_playlist(conn: &Connection, playlist_id: i64, new_name: &str) -> Result<usize> {
    conn.execute(
        "UPDATE playlists SET name = ?1 WHERE id = ?2",
        params![new_name.trim(), playlist_id],
    )
}

pub fn remove_track_from_playlist(
    conn: &Connection,
    playlist_id: i64,
    track_key: &str,
) -> Result<usize> {
    conn.execute(
        "DELETE FROM playlist_tracks WHERE playlist_id = ?1 AND track_key = ?2",
        params![playlist_id, track_key],
    )
}

pub fn list_likes(conn: &Connection) -> Result<Vec<Track>> {
    let mut stmt = conn.prepare(
        "SELECT track_key, source, youtube_id, spotify_id, title, artist, album, duration_sec, thumbnail
         FROM liked_tracks ORDER BY liked_at DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Track {
            track_key: r.get(0)?,
            source: r.get(1)?,
            youtube_id: r.get(2)?,
            spotify_id: r.get(3)?,
            title: r.get(4)?,
            artist: r.get(5)?,
            album: r.get(6)?,
            duration_sec: r.get(7)?,
            thumbnail: r.get(8)?,
        })
    })?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn list_history(conn: &Connection, limit: i64) -> Result<Vec<Track>> {
    let mut stmt = conn.prepare(
        "SELECT track_key, source, youtube_id, spotify_id, title, artist, album, duration_sec, thumbnail
         FROM play_history ORDER BY id DESC LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![limit], |r| {
        Ok(Track {
            track_key: r.get(0)?,
            source: r.get(1)?,
            youtube_id: r.get(2)?,
            spotify_id: r.get(3)?,
            title: r.get(4)?,
            artist: r.get(5)?,
            album: r.get(6)?,
            duration_sec: r.get(7)?,
            thumbnail: r.get(8)?,
        })
    })?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}
