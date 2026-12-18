//! What the signed-in account's library holds, for album menus to offer Save to library or
//! Remove from library. Kept here, as the downloads index is for Download or Show in
//! folder: those menus are drawn from every list and shelf. A song's own row says whether
//! it's saved (`ytm::in_library`).

use std::collections::HashSet;
use std::sync::{LazyLock, RwLock};

/// Library › Albums; `None` signed out: nothing is saved, nor offered to be.
static ALBUMS: RwLock<Option<HashSet<String>>> = RwLock::new(None);
/// Library › Playlists; `None` signed out: nothing is saved, nor offered to be.
static PLAYLISTS: RwLock<Option<HashSet<String>>> = RwLock::new(None);
/// Locally saved external albums (Apple Music, Spotify, Deezer, SoundCloud, Zing MP3).
static EXTERNAL_ALBUMS: LazyLock<RwLock<HashSet<String>>> = LazyLock::new(|| RwLock::new(HashSet::new()));
/// Locally saved external playlists/charts.
static EXTERNAL_PLAYLISTS: LazyLock<RwLock<HashSet<String>>> = LazyLock::new(|| RwLock::new(HashSet::new()));

/// Signed in (with nothing known saved yet) or out, or another channel.
pub fn reset(signed_in: bool) {
    *ALBUMS.write().unwrap_or_else(|e| e.into_inner()) = signed_in.then(HashSet::new);
    *PLAYLISTS.write().unwrap_or_else(|e| e.into_inner()) = signed_in.then(HashSet::new);
    crate::ytm::forget_library_toggles();
    crate::ytm::forget_speed_dial();
}

/// Replace the locally saved external collection index (called on startup).
pub fn set_external<'a>(albums: impl Iterator<Item = &'a str>, playlists: impl Iterator<Item = &'a str>) {
    *EXTERNAL_ALBUMS.write().unwrap_or_else(|e| e.into_inner()) = albums.map(str::to_owned).collect();
    *EXTERNAL_PLAYLISTS.write().unwrap_or_else(|e| e.into_inner()) = playlists.map(str::to_owned).collect();
}

/// Whether the album is in the library; `None` signed out (except external albums, which are local).
pub fn album(id: &str) -> Option<bool> {
    if crate::sources::is_external_collection_id(id) {
        return Some(EXTERNAL_ALBUMS.read().unwrap_or_else(|e| e.into_inner()).contains(id));
    }
    ALBUMS.read().unwrap_or_else(|e| e.into_inner()).as_ref().map(|a| a.contains(id))
}

pub fn albums_in<'a>(ids: impl Iterator<Item = &'a str>) {
    if let Some(a) = ALBUMS.write().unwrap_or_else(|e| e.into_inner()).as_mut() {
        *a = ids.map(str::to_owned).collect();
    }
}

/// Optimistically insert or remove an album ID so menus and buttons flip on the first click.
pub fn set_album(id: &str, saved: bool) {
    if crate::sources::is_external_collection_id(id) {
        let mut ext = EXTERNAL_ALBUMS.write().unwrap_or_else(|e| e.into_inner());
        if saved {
            ext.insert(id.to_owned());
        } else {
            ext.remove(id);
        }
    }
    if let Some(a) = ALBUMS.write().unwrap_or_else(|e| e.into_inner()).as_mut() {
        if saved {
            a.insert(id.to_owned());
        } else {
            a.remove(id);
        }
    }
}

/// Whether the playlist is in the library; `None` signed out (except external playlists, which are local).
pub fn playlist(id: &str) -> Option<bool> {
    if crate::sources::is_external_collection_id(id) {
        return Some(EXTERNAL_PLAYLISTS.read().unwrap_or_else(|e| e.into_inner()).contains(id));
    }
    PLAYLISTS.read().unwrap_or_else(|e| e.into_inner()).as_ref().map(|p| p.contains(id))
}

pub fn playlists_in<'a>(ids: impl Iterator<Item = &'a str>) {
    if let Some(p) = PLAYLISTS.write().unwrap_or_else(|e| e.into_inner()).as_mut() {
        *p = ids.map(str::to_owned).collect();
    }
}

/// Optimistically insert or remove a playlist ID so sidebar & card menus flip on the first click.
pub fn set_playlist(id: &str, saved: bool) {
    if crate::sources::is_external_collection_id(id) {
        let mut ext = EXTERNAL_PLAYLISTS.write().unwrap_or_else(|e| e.into_inner());
        if saved {
            ext.insert(id.to_owned());
        } else {
            ext.remove(id);
        }
    }
    if let Some(p) = PLAYLISTS.write().unwrap_or_else(|e| e.into_inner()).as_mut() {
        if saved {
            p.insert(id.to_owned());
        } else {
            p.remove(id);
        }
    }
}
