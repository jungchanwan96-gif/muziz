//! Built-in first-launch defaults for Muziz so a fresh install on any Mac starts
//! with the curated visual, audio, mini player, and localization preferences intact
//! without shipping any personal credentials, history, or screen coordinates.

use std::collections::BTreeMap;
use std::path::Path;

/// Sanitized snapshot of the user's current settings (excludes accounts, sessions,
/// playback history, window geometry, and host-specific hardware/paths).
const DEFAULT_PREFS: &[(&str, &str)] = &[
    ("accent_controls", "0"),
    ("ambient_light", "1"),
    ("anim_bg", "1"),
    ("anim_speed", "1.00"),
    ("animated_covers", "1"),
    ("appearance", "dark"),
    ("auto_mini_on_focus_loss", "1"),
    ("autoplay", "1"),
    ("backup_stream", "1"),
    ("balance", "0"),
    ("bg_brightness", "1.00"),
    ("bg_speed", "1.00"),
    ("centered_search_bar", "1"),
    ("classic_titlebar", "0"),
    ("close_to_tray", "0"),
    ("comments", "0"),
    ("content_country", "VN"),
    ("content_language", "vi"),
    ("crossfade", "1"),
    ("crossfade_secs", "5"),
    ("crossfade_skips", "1"),
    ("crossfade_style", "smooth"),
    ("crossfeed", "strong"),
    ("custom_accent", ""),
    ("dim_bright", "1"),
    (
        "discord",
        r#"{"when_paused":false,"hide_details":false,"app_name":"","status":"line1","lines":["title","artist","album"],"art":true,"badge":"nothing","progress":true,"links":[true,false],"art_link":false,"show_buttons":true,"buttons":["song","none"]}"#,
    ),
    ("discord_enabled", "1"),
    ("download_folder_per_list", "0"),
    ("download_format", "aac"),
    ("download_liked", "0"),
    ("download_lyrics", "synced"),
    ("download_opus_only", "0"),
    ("eq", "0"),
    ("eq_gains", "0,0,0,0,0,0,0,0,0,0"),
    ("eq_no_clip", "1"),
    ("exclusive_audio", "1"),
    ("flat_bg", "0"),
    ("font", "SF Pro Text"),
    ("gapless", "1"),
    ("glass_on", "1"),
    ("hidden_home_sections", "[]"),
    ("hide_explicit", "0"),
    ("hide_search_videos", "0"),
    ("high_quality", "1"),
    ("keep_pitch", "1"),
    ("keep_screen_on", "1"),
    ("kept_cleanup", "0"),
    ("language", "vi-VN"),
    ("last_version", env!("CARGO_PKG_VERSION")),
    ("log_volume", "1"),
    ("lyric_deco_scale", "1.00"),
    ("lyric_lang", "vi"),
    ("lyric_look", "apple-music"),
    ("lyric_offset", "0.0"),
    (
        "lyric_providers",
        "bLyrics-richsynced,unison-richsynced,binimum-richsynced,lyricsplus-richsynced,apple-richsynced,unison-wordsynced,portato-richsynced,d_netease-wordsynced,bLyrics-synced,unison-synced,binimum-synced,lyricsplus-synced,apple-synced,lrclib-synced,legato-synced,d_netease-synced,yt-captions,original-retimed,unison-plain,lrclib-plain,lyricsovh-plain,d_netease-plain,yt-lyrics",
    ),
    ("lyric_scale", "1.00"),
    ("lyric_trim_line", "0.0"),
    ("lyric_trim_word", "0.0"),
    ("lyric_weight", ""),
    ("lyrics_full_rate", "0"),
    ("media_controls", "1"),
    ("mini_all_spaces", "1"),
    ("mini_cover_bg", "1"),
    ("mini_cover_blur", "5"),
    ("mini_cover_opacity", "50"),
    ("mini_lyrics", "1"),
    ("mini_lyrics_autohide", "1"),
    ("mini_pill_extended", "1"),
    ("mini_pill_opacity", "100"),
    ("mini_pinned", "1"),
    ("mini_swipe_to_corner", "1"),
    ("mono", "0"),
    ("normalize", "0"),
    ("np_art", "0"),
    ("pause_fade", "1"),
    ("pick_up_queue", "1"),
    ("play_songs", "0"),
    ("podcasts", "0"),
    ("queue_width", "340"),
    ("quick_lyric_scroll", "0"),
    ("ratings_confirm_unlike", "0"),
    ("ratings_dim_disliked", "1"),
    ("ratings_dislike_notices", "1"),
    ("ratings_list_icons", "1"),
    ("ratings_player_button", "1"),
    ("ratings_skip_disliked", "0"),
    ("ratings_unlike_hold_ms", "600"),
    ("ratings_unlike_notices", "1"),
    ("reactive_bg", "1"),
    ("restricted_mode", "0"),
    ("resume_on_open", "0"),
    ("reverb_room", "big_hall"),
    ("rubber_band", "1"),
    ("seek_knob_always", "0"),
    ("show_roman", "1"),
    ("show_trans", "1"),
    ("show_video", "1"),
    ("shuffle_unplayed_albums", "0"),
    ("sidebar_collapsed", "1"),
    ("skip_silence", "1"),
    ("smart_shuffle", "1"),
    ("smooth_scroll", "1"),
    ("song_notifications", "0"),
    ("spatial_audio", "0"),
    ("spatial_mode", "stage"),
    ("sponsorblock", "1"),
    ("start_page", "home"),
    ("tempo", "1"),
    ("theme", "dynamic-background"),
    ("time_left", "0"),
    ("tray_click_plays", "0"),
    ("video_fill", "0"),
    ("video_quality", "0"),
    ("visualizer", "0"),
    ("volume_step", "5"),
    ("youtube_links", "0"),
];

const SIDECARS: &[(&str, &str)] = &[
    ("mini_style", "pill"),
    ("renderer", "opengl"),
    ("app_icon", "classic"),
];

/// Formats `DEFAULT_PREFS` as an `eframe`-compatible `app.ron` map.
pub fn build_app_ron() -> String {
    let map: BTreeMap<&str, &str> = DEFAULT_PREFS.iter().copied().collect();
    // JSON object maps with string values use the exact same quoting/escaping rules as RON maps.
    serde_json::to_string_pretty(&map).unwrap_or_default()
}

/// Seeds `data_dir` with default settings only on a clean install (when `app.ron` does not exist yet)
/// and skips isolated test/dev profiles (`YTM_DATA_DIR`, `YTM_BACKGROUND`).
pub fn seed(data_dir: &Path) {
    if std::env::var_os("YTM_DATA_DIR").is_some() || std::env::var_os("YTM_BACKGROUND").is_some() {
        return;
    }
    seed_into(data_dir);
}

fn seed_into(data_dir: &Path) {
    let app_ron = data_dir.join("app.ron");
    if app_ron.exists() {
        return;
    }
    if let Err(e) = std::fs::create_dir_all(data_dir) {
        log::warn!("defaults: couldn't create {}: {e}", data_dir.display());
        return;
    }
    if let Err(e) = std::fs::write(&app_ron, build_app_ron()) {
        log::warn!("defaults: couldn't write {}: {e}", app_ron.display());
        return;
    }
    for (file, value) in SIDECARS {
        let path = data_dir.join(file);
        if !path.exists() {
            let _ = std::fs::write(path, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_clean_defaults_and_never_overwrites_existing() {
        let dir = std::env::temp_dir().join(format!("muziz-defaults-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        seed_into(&dir);

        let parsed: BTreeMap<String, String> = serde_json::from_str(&std::fs::read_to_string(dir.join("app.ron")).unwrap()).unwrap();
        assert_eq!(parsed.get("theme").map(String::as_str), Some("dynamic-background"));
        assert_eq!(parsed.get("font").map(String::as_str), Some("SF Pro Text"));
        assert_eq!(parsed.get("language").map(String::as_str), Some("vi-VN"));
        assert_eq!(parsed.get("lyric_look").map(String::as_str), Some("apple-music"));
        assert_eq!(parsed.get("auto_mini_on_focus_loss").map(String::as_str), Some("1"));
        assert_eq!(parsed.get("sidebar_collapsed").map(String::as_str), Some("1"));
        assert_eq!(std::fs::read_to_string(dir.join("mini_style")).unwrap(), "pill");
        assert_eq!(std::fs::read_to_string(dir.join("renderer")).unwrap(), "opengl");
        assert_eq!(std::fs::read_to_string(dir.join("app_icon")).unwrap(), "classic");

        for forbidden in [
            "session",
            "account_cache",
            "lyrics_jwt",
            "window",
            "mini_pill_window",
            "mini_window",
            "egui",
            "resume_points",
            "playlist_left_at",
            "kept_downloaded",
            "output_device",
            "download_dir",
            "autostart",
            "jam_name",
            "remote_enabled",
            "local_network",
        ] {
            assert!(!parsed.contains_key(forbidden), "forbidden key leaked: {forbidden}");
        }

        // Must never overwrite existing user settings.
        std::fs::write(dir.join("app.ron"), "{\"theme\":\"midnight\"}").unwrap();
        seed_into(&dir);
        assert_eq!(std::fs::read_to_string(dir.join("app.ron")).unwrap(), "{\"theme\":\"midnight\"}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn discord_json_default_parses_cleanly() {
        let raw = DEFAULT_PREFS.iter().find(|(k, _)| *k == "discord").unwrap().1;
        let prefs: crate::discord::Prefs = serde_json::from_str(raw).unwrap();
        assert!(prefs.progress);
        assert!(prefs.show_buttons);
    }
}
