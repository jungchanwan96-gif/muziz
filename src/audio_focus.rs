//! Exclusive audio focus across the desktop:
//! - When Muziz starts playing while another app on the computer is outputting audio,
//!   pause external music/video sources automatically.
//! - Conversely, when Muziz is playing and an external app begins outputting sustained
//!   audio, pause Muziz cleanly.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crossbeam_channel::{Receiver, Sender};

/// Poll interval while Muziz is actively playing and monitoring external audio sources.
/// Well below `EXTERNAL_DEBOUNCE` (550 ms) while avoiding excessive `coreaudiod` IPC wakeups.
const POLL_INTERVAL: Duration = Duration::from_millis(350);
/// Minimum continuous duration an external stream must output before pausing Muziz
/// (filters out brief notification chimes and UI sound effects).
const EXTERNAL_DEBOUNCE: Duration = Duration::from_millis(550);
/// Cooldown after Muziz starts playing so external apps have time to flush buffers after
/// receiving a pause command without triggering a ping-pong pause back on Muziz.
const PLAY_GRACE: Duration = Duration::from_millis(1400);
/// Brief hold before claiming OS Now Playing when pausing an active external app.
const MEDIA_HANDOFF_MS: u64 = 800;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ExternalStream {
    /// Stable key identifying this process/player for rising-edge & settle tracking.
    pub key: String,
    /// Native process id (0 when tracked by bus/session name).
    pub pid: i32,
    /// Owning app bundle ID / player name (used for targeted pause commands).
    pub app_id: String,
}

#[derive(Clone, Copy, Debug)]
enum FocusCmd {
    SetEnabled(bool),
    AppPlaying(bool),
    Suppressed(bool),
}

#[derive(Debug, PartialEq, Eq)]
enum FocusAction {
    None,
    PauseExternal,
    PauseApp,
}

pub struct AudioFocus {
    tx: Sender<FocusCmd>,
    pause_app: Arc<AtomicBool>,
    buffering: Arc<AtomicBool>,
    media_hold_until_ms: Arc<AtomicU64>,
    media_suppress_pause_ms: Arc<AtomicU64>,
    sent_enabled: bool,
    sent_playing: bool,
    sent_suppressed: bool,
}

impl AudioFocus {
    pub fn spawn(
        wake: impl Fn() + Send + Sync + 'static,
        audio: crate::audio::AudioHandle,
        enabled: bool,
        media_suppress_pause_ms: Arc<AtomicU64>,
    ) -> Option<Self> {
        let (tx, rx) = crossbeam_channel::unbounded();
        let pause_app = Arc::new(AtomicBool::new(false));
        let buffering = Arc::new(AtomicBool::new(false));
        let media_hold_until_ms = Arc::new(AtomicU64::new(0));
        let (pause_out, buf_out, hold_out, suppress_out) = (
            pause_app.clone(),
            buffering.clone(),
            media_hold_until_ms.clone(),
            media_suppress_pause_ms.clone(),
        );
        std::thread::Builder::new()
            .name("audio-focus".into())
            .spawn(move || {
                run_worker(rx, wake, audio, enabled, pause_out, buf_out, hold_out, suppress_out);
            })
            .ok()?;
        Some(Self {
            tx,
            pause_app,
            buffering,
            media_hold_until_ms,
            media_suppress_pause_ms,
            sent_enabled: enabled,
            sent_playing: false,
            sent_suppressed: false,
        })
    }

    pub fn sync(&mut self, enabled: bool, app_playing: bool, buffering: bool, suppressed: bool) {
        self.buffering.store(buffering, Ordering::Relaxed);
        if enabled != self.sent_enabled {
            self.sent_enabled = enabled;
            let _ = self.tx.send(FocusCmd::SetEnabled(enabled));
        }
        if suppressed != self.sent_suppressed {
            self.sent_suppressed = suppressed;
            let _ = self.tx.send(FocusCmd::Suppressed(suppressed));
        }
        if app_playing != self.sent_playing {
            self.sent_playing = app_playing;
            if enabled && app_playing && os::has_active_external() {
                self.media_hold_until_ms
                    .store(epoch_ms().saturating_add(MEDIA_HANDOFF_MS), Ordering::Relaxed);
            } else if !app_playing {
                self.media_hold_until_ms.store(0, Ordering::Relaxed);
            }
            let _ = self.tx.send(FocusCmd::AppPlaying(app_playing));
        }
    }

    pub fn take_pause_app(&self) -> bool {
        self.pause_app.swap(false, Ordering::AcqRel)
    }

    pub fn holds_media_claim(&self) -> bool {
        let until = self.media_hold_until_ms.load(Ordering::Relaxed);
        until > 0 && epoch_ms() < until
    }

    pub fn is_media_pause_suppressed(&self) -> bool {
        let until = self.media_suppress_pause_ms.load(Ordering::Relaxed);
        until > 0 && epoch_ms() < until
    }
}

pub fn epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[allow(clippy::too_many_arguments)]
fn run_worker(
    rx: Receiver<FocusCmd>,
    wake: impl Fn() + Send + Sync + 'static,
    audio: crate::audio::AudioHandle,
    initial_enabled: bool,
    pause_app: Arc<AtomicBool>,
    buffering: Arc<AtomicBool>,
    media_hold_until_ms: Arc<AtomicU64>,
    media_suppress_pause_ms: Arc<AtomicU64>,
) {
    let mut state = MonitorState::new(initial_enabled);
    loop {
        // When disabled OR while Muziz is paused/idle, sleep with 0% CPU and zero CoreAudio IPC
        // until `AudioFocus::sync` wakes us with a state change (e.g. AppPlaying(true)).
        let live_now = audio.status.playing.load(Ordering::Relaxed) || buffering.load(Ordering::Relaxed);
        let need_poll = state.enabled && (state.app_playing || live_now);
        let recv = if need_poll {
            rx.recv_timeout(POLL_INTERVAL)
        } else {
            match rx.recv() {
                Ok(cmd) => Ok(cmd),
                Err(_) => return,
            }
        };
        let mut cmds = Vec::new();
        match recv {
            Ok(cmd) => cmds.push(cmd),
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => return,
        }
        while let Ok(cmd) = rx.try_recv() {
            cmds.push(cmd);
        }

        let now = Instant::now();
        // Always read live playback directly from AudioHandle + buffering atomic so background,
        // minimized, or occluded windows (where UI frames pause) never go stale.
        let live_playing = audio.status.playing.load(Ordering::Relaxed) || buffering.load(Ordering::Relaxed);
        let cmd_starts_play = cmds.iter().any(|c| matches!(c, FocusCmd::AppPlaying(true)));
        let active = if state.enabled && (state.app_playing || live_playing || cmd_starts_play) {
            os::active_external_outputs()
        } else {
            Vec::new()
        };
        let keys: HashSet<String> = active.iter().map(|s| s.key.clone()).collect();

        let mut want_pause_external = false;
        let mut want_pause_app = false;
        if cmds.is_empty() {
            let sync_playing = (live_playing != state.app_playing).then_some(live_playing);
            match state.step(now, None, sync_playing, None, &keys) {
                FocusAction::PauseExternal => want_pause_external = true,
                FocusAction::PauseApp => want_pause_app = true,
                FocusAction::None => {}
            }
        } else {
            for cmd in cmds {
                let (en, pl, sup) = match cmd {
                    FocusCmd::SetEnabled(v) => (Some(v), None, None),
                    FocusCmd::AppPlaying(v) => (None, Some(v), None),
                    FocusCmd::Suppressed(v) => (None, None, Some(v)),
                };
                match state.step(now, en, pl, sup, &keys) {
                    FocusAction::PauseExternal => want_pause_external = true,
                    FocusAction::PauseApp => want_pause_app = true,
                    FocusAction::None => {}
                }
            }
        }

        if want_pause_external {
            if !active.is_empty() {
                log::info!(
                    "audio focus: app started playing; stopping external audio sources ({:?})",
                    active.iter().map(|s| &s.app_id).collect::<Vec<_>>()
                );
                media_suppress_pause_ms.store(epoch_ms().saturating_add(900), Ordering::Relaxed);
                os::pause_external_outputs(&active);
            }
            media_hold_until_ms.store(0, Ordering::Relaxed);
            wake();
        }
        if want_pause_app {
            log::info!(
                "audio focus: external audio started ({:?}); pausing app playback directly",
                active.iter().map(|s| &s.key).collect::<Vec<_>>()
            );
            // Send Pause straight to the audio engine so occluded/minimized/fullscreen-Space
            // windows stop immediately without waiting for a UI frame.
            audio.send(crate::audio::AudioCmd::Pause);
            buffering.store(false, Ordering::Relaxed);
            state.on_app_paused();
            pause_app.store(true, Ordering::Release);
            wake();
        }
    }
}

struct MonitorState {
    enabled: bool,
    app_playing: bool,
    suppressed: bool,
    grace_until: Option<Instant>,
    settled_existing: HashSet<String>,
    pending_external_since: Option<Instant>,
}

impl MonitorState {
    fn new(enabled: bool) -> Self {
        Self {
            enabled,
            app_playing: false,
            suppressed: false,
            grace_until: None,
            settled_existing: HashSet::new(),
            pending_external_since: None,
        }
    }

    fn on_app_paused(&mut self) {
        self.app_playing = false;
        self.grace_until = None;
        self.settled_existing.clear();
        self.pending_external_since = None;
    }

    fn step(
        &mut self,
        now: Instant,
        set_enabled: Option<bool>,
        set_playing: Option<bool>,
        set_suppressed: Option<bool>,
        active_keys: &HashSet<String>,
    ) -> FocusAction {
        if let Some(en) = set_enabled {
            self.enabled = en;
            if !en {
                self.grace_until = None;
                self.settled_existing.clear();
                self.pending_external_since = None;
            }
        }
        if let Some(sup) = set_suppressed {
            self.suppressed = sup;
            if sup {
                self.pending_external_since = None;
            }
        }

        let prev_playing = self.app_playing;
        if let Some(playing) = set_playing {
            self.app_playing = playing;
        }

        if !self.enabled || self.suppressed {
            return FocusAction::None;
        }

        // Direction 1: App transitioned into playing -> stop any external audio already active.
        if !prev_playing && self.app_playing {
            self.grace_until = Some(now + PLAY_GRACE);
            self.settled_existing = active_keys.clone();
            self.pending_external_since = None;
            if !active_keys.is_empty() {
                return FocusAction::PauseExternal;
            }
            return FocusAction::None;
        }

        if !self.app_playing {
            self.grace_until = None;
            self.settled_existing.clear();
            self.pending_external_since = None;
            return FocusAction::None;
        }

        // Forget external sources once they have stopped outputting, so a future restart counts
        // as a fresh rising edge ("and vice versa").
        self.settled_existing.retain(|k| active_keys.contains(k));

        if self.grace_until.is_some_and(|u| now < u) {
            self.pending_external_since = None;
            return FocusAction::None;
        }
        self.grace_until = None;

        let has_new_external = active_keys.iter().any(|k| !self.settled_existing.contains(k));
        if has_new_external {
            let since = *self.pending_external_since.get_or_insert(now);
            if now.saturating_duration_since(since) >= EXTERNAL_DEBOUNCE {
                self.pending_external_since = None;
                self.settled_existing.extend(active_keys.iter().cloned());
                return FocusAction::PauseApp;
            }
        } else {
            self.pending_external_since = None;
        }

        FocusAction::None
    }
}

#[cfg(target_os = "macos")]
mod os {
    use std::collections::HashSet;
    use std::ffi::{CStr, c_char, c_void};
    use std::mem::size_of;
    use std::process::{Command, Stdio};
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_foundation::NSString;

    use super::ExternalStream;

    static SKIP_BROWSER_JS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct AudioObjectPropertyAddress {
        selector: u32,
        scope: u32,
        element: u32,
    }

    const fn fourcc(s: &[u8; 4]) -> u32 {
        u32::from_be_bytes(*s)
    }

    const K_AUDIO_OBJECT_SYSTEM_OBJECT: u32 = 1;
    const K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL: u32 = fourcc(b"glob");
    const K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN: u32 = 0;
    const K_AUDIO_HARDWARE_PROPERTY_PROCESS_OBJECT_LIST: u32 = fourcc(b"prs#");
    const K_AUDIO_PROCESS_PROPERTY_PID: u32 = fourcc(b"ppid");
    const K_AUDIO_PROCESS_PROPERTY_BUNDLE_ID: u32 = fourcc(b"pbid");
    const K_AUDIO_PROCESS_PROPERTY_IS_RUNNING_OUTPUT: u32 = fourcc(b"piro");
    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

    const K_CF_NUMBER_SINT32_TYPE: isize = 3;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringGetCString(the_string: *const c_void, buffer: *mut c_char, buffer_size: isize, encoding: u32) -> u8;
        fn CFStringCreateWithCString(alloc: *const c_void, c_str: *const c_char, encoding: u32) -> *const c_void;
        fn CFRelease(cf: *const c_void);
        fn CFGetTypeID(cf: *const c_void) -> usize;
        fn CFStringGetTypeID() -> usize;
        fn CFNumberGetTypeID() -> usize;
        fn CFArrayGetTypeID() -> usize;
        fn CFDictionaryGetTypeID() -> usize;
        fn CFDictionaryGetCount(the_dict: *const c_void) -> isize;
        fn CFDictionaryGetKeysAndValues(the_dict: *const c_void, keys: *mut *const c_void, values: *mut *const c_void);
        fn CFDictionaryGetValue(the_dict: *const c_void, key: *const c_void) -> *const c_void;
        fn CFArrayGetCount(the_array: *const c_void) -> isize;
        fn CFArrayGetValueAtIndex(the_array: *const c_void, idx: isize) -> *const c_void;
        fn CFNumberGetValue(number: *const c_void, the_type: isize, value_ptr: *mut c_void) -> u8;
    }

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPMCopyAssertionsByProcess(assertions_by_pid: *mut *const c_void) -> i32;
    }

    #[link(name = "CoreAudio", kind = "framework")]
    unsafe extern "C" {
        fn AudioObjectGetPropertyDataSize(
            object_id: u32,
            address: *const AudioObjectPropertyAddress,
            qualifier_data_size: u32,
            qualifier_data: *const c_void,
            out_data_size: *mut u32,
        ) -> i32;
        fn AudioObjectGetPropertyData(
            object_id: u32,
            address: *const AudioObjectPropertyAddress,
            qualifier_data_size: u32,
            qualifier_data: *const c_void,
            io_data_size: *mut u32,
            out_data: *mut c_void,
        ) -> i32;
    }

    unsafe extern "C" {
        fn proc_pidpath(pid: i32, buffer: *mut c_void, buffersize: u32) -> i32;
        fn proc_pidinfo(pid: i32, flavor: i32, arg: u64, buffer: *mut c_void, buffersize: i32) -> i32;
    }

    const PROC_PIDTBSDINFO: i32 = 3;

    #[repr(C)]
    struct ProcBsdInfo {
        pbi_flags: u32,
        pbi_status: u32,
        pbi_xstatus: u32,
        pbi_pid: u32,
        pbi_ppid: u32,
        _rest: [u8; 116],
    }

    const SELF_BUNDLE_ID: &str = "io.github.jungchanwan96-gif.muziz";

    fn is_ignored_process(bundle_id: &str, exe_path: &str) -> bool {
        if bundle_id == SELF_BUNDLE_ID {
            return true;
        }
        const IGNORED_EXACT: &[&str] = &[
            "systemsoundserverd",
            "coreaudiod",
            "audiomxd",
            "mediaremoted",
            "com.apple.controlcenter",
            "com.apple.universalaccessd",
            "com.apple.PowerChime",
            "com.apple.CoreSpeech",
            "com.apple.assistantd",
            "com.apple.cloudpaird",
            "com.apple.soundanalysisd",
            "com.apple.notificationcenterui",
            "com.apple.loginwindow",
            "com.apple.dock",
            "com.apple.finder",
            "com.apple.SiriNCService",
        ];
        if IGNORED_EXACT.contains(&bundle_id) {
            return true;
        }
        const IGNORED_PREFIXES: &[&str] = &[
            "com.apple.accessibility.",
            "com.apple.Siri",
            "com.apple.speech.",
            "com.apple.cmio.",
            "com.apple.audio.",
            "com.apple.TextInput",
        ];
        if IGNORED_PREFIXES.iter().any(|p| bundle_id.starts_with(p)) {
            return true;
        }
        if bundle_id.is_empty()
            && (exe_path.is_empty() || exe_path.starts_with("/System/") || exe_path.starts_with("/usr/"))
        {
            return true;
        }
        false
    }

    /// Messaging, mail, and chat apps whose short send/receive UI sound effects briefly wake
    /// CoreAudio output (`isRunningOutput == 1`) and keep the HAL client warm even though no
    /// music or video is playing. Raw CoreAudio output from these apps is ignored; sustained
    /// media/video/call playback (which acquires an IOKit media power assertion) is still honored.
    pub(super) fn is_chat_or_notification_app(bundle_id: &str) -> bool {
        const CHAT_APPS: &[&str] = &[
            "ru.keepcoder.Telegram",
            "org.telegram.desktop",
            "com.tdesktop.Telegram",
            "ph.telegra.Telegraph",
            "com.vng.zalo",
            "com.apple.MobileSMS",
            "com.apple.mail",
            "com.tinyspeck.slackmacgap",
            "net.whatsapp.WhatsApp",
            "desktop.WhatsApp",
            "com.facebook.archon",
            "com.facebook.archon.developerID",
            "com.viber.osx",
            "jp.naver.line.mac",
            "com.tencent.xinWeChat",
            "com.microsoft.Outlook",
        ];
        if CHAT_APPS.iter().any(|&id| bundle_id.eq_ignore_ascii_case(id)) {
            return true;
        }
        let low = bundle_id.to_ascii_lowercase();
        low.contains("telegram") || low.starts_with("com.vng.zalo")
    }

    pub fn has_active_external() -> bool {
        !active_external_outputs().is_empty()
    }

    pub fn active_external_outputs() -> Vec<ExternalStream> {
        let self_pid = std::process::id() as i32;
        let addr = AudioObjectPropertyAddress {
            selector: K_AUDIO_HARDWARE_PROPERTY_PROCESS_OBJECT_LIST,
            scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
            element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
        };
        let mut size = 0u32;
        if unsafe { AudioObjectGetPropertyDataSize(K_AUDIO_OBJECT_SYSTEM_OBJECT, &addr, 0, std::ptr::null(), &mut size) } != 0 || size == 0 {
            return Vec::new();
        }
        let count = size as usize / size_of::<u32>();
        let mut objs = vec![0u32; count];
        if unsafe { AudioObjectGetPropertyData(K_AUDIO_OBJECT_SYSTEM_OBJECT, &addr, 0, std::ptr::null(), &mut size, objs.as_mut_ptr().cast()) } != 0 {
            return Vec::new();
        }
        let actual = size as usize / size_of::<u32>();
        objs.truncate(actual);

        let mut streams = Vec::new();
        let mut active_ca_apps = HashSet::new();
        for obj in objs {
            let mut running = 0u32;
            let mut rsz = size_of::<u32>() as u32;
            let raddr = AudioObjectPropertyAddress {
                selector: K_AUDIO_PROCESS_PROPERTY_IS_RUNNING_OUTPUT,
                scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
                element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
            };
            if unsafe { AudioObjectGetPropertyData(obj, &raddr, 0, std::ptr::null(), &mut rsz, (&mut running as *mut u32).cast()) } != 0 || running == 0 {
                continue;
            }

            let mut pid = 0i32;
            let mut psz = size_of::<i32>() as u32;
            let paddr = AudioObjectPropertyAddress {
                selector: K_AUDIO_PROCESS_PROPERTY_PID,
                scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
                element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
            };
            if unsafe { AudioObjectGetPropertyData(obj, &paddr, 0, std::ptr::null(), &mut psz, (&mut pid as *mut i32).cast()) } != 0
                || pid <= 0
                || pid == self_pid
            {
                continue;
            }

            let bundle_id = read_process_bundle_id(obj);
            let exe_path = read_pid_path(pid);
            if is_ignored_process(&bundle_id, &exe_path) {
                continue;
            }
            let app_id = resolve_parent_app_bundle_id(pid, &bundle_id, &exe_path).unwrap_or_else(|| bundle_id.clone());
            if app_id == SELF_BUNDLE_ID {
                continue;
            }
            active_ca_apps.insert(app_id.clone());
            if is_chat_or_notification_app(&app_id) || is_chat_or_notification_app(&bundle_id) {
                continue;
            }
            streams.push(ExternalStream {
                key: format!("ca:{pid}:{app_id}"),
                pid,
                app_id,
            });
        }
        collect_media_power_assertions(self_pid, &active_ca_apps, &mut streams);
        streams
    }

    fn cf_to_string(cf: *const c_void) -> Option<String> {
        if cf.is_null() || unsafe { CFGetTypeID(cf) != CFStringGetTypeID() } {
            return None;
        }
        let mut buf = [0 as c_char; 512];
        let ok = unsafe { CFStringGetCString(cf, buf.as_mut_ptr(), buf.len() as isize, K_CF_STRING_ENCODING_UTF8) };
        if ok == 0 {
            return None;
        }
        Some(unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned())
    }

    fn cf_to_i32(cf: *const c_void) -> Option<i32> {
        if cf.is_null() || unsafe { CFGetTypeID(cf) != CFNumberGetTypeID() } {
            return None;
        }
        let mut val = 0i32;
        let ok = unsafe { CFNumberGetValue(cf, K_CF_NUMBER_SINT32_TYPE, (&mut val as *mut i32).cast()) };
        (ok != 0).then_some(val)
    }

    enum MediaAssertion {
        None,
        Audio,
        Video,
    }

    fn classify_media_assertion(assert_type: &str, assert_name: &str) -> MediaAssertion {
        let valid_type = matches!(
            assert_type,
            "PreventUserIdleDisplaySleep"
                | "NoDisplaySleepAssertion"
                | "PreventUserIdleSystemSleep"
                | "NoIdleSleepAssertion"
        );
        if !valid_type {
            return MediaAssertion::None;
        }
        let low = assert_name.to_ascii_lowercase();
        const AUDIO_KW: &[&str] = &[
            "playing audio",
            "audio-playing",
            "audio wake lock",
            "audiowakelock",
            "audio playback",
            "music playback",
            "sound playback",
            "webrtc",
        ];
        if AUDIO_KW.iter().any(|kw| low.contains(kw)) {
            return MediaAssertion::Audio;
        }
        const VIDEO_KW: &[&str] = &[
            "playing video",
            "video wake lock",
            "videowakelock",
            "media playback",
            "playing media",
            "avplayer",
            "playing youtube",
            "spotify",
            "vlc",
            "iina",
            "mpv",
        ];
        if VIDEO_KW.iter().any(|kw| low.contains(kw)) {
            return MediaAssertion::Video;
        }
        MediaAssertion::None
    }

    /// Reads active IOKit power assertions created by external browsers/players while actively
    /// playing audio or video. Unlike Chromium's `AudioService` (which can keep CoreAudio
    /// `is_running_output == 1` warm for 10-15s after `<video>.pause()`), Chromium/Safari/VLC
    /// release their media assertion immediately on pause and acquire a fresh `AssertionID`
    /// on resume — letting us catch Direction 2 restarts cleanly even during CoreAudio tail.
    fn collect_media_power_assertions(self_pid: i32, active_ca_apps: &HashSet<String>, out: &mut Vec<ExternalStream>) {
        let mut dict: *const c_void = std::ptr::null();
        if unsafe { IOPMCopyAssertionsByProcess(&mut dict) } != 0 || dict.is_null() {
            return;
        }
        let count = unsafe { CFDictionaryGetCount(dict) };
        if count <= 0 {
            unsafe { CFRelease(dict) };
            return;
        }
        let k_type = unsafe { CFStringCreateWithCString(std::ptr::null(), c"AssertType".as_ptr(), K_CF_STRING_ENCODING_UTF8) };
        let k_name = unsafe { CFStringCreateWithCString(std::ptr::null(), c"AssertName".as_ptr(), K_CF_STRING_ENCODING_UTF8) };
        let k_id = unsafe { CFStringCreateWithCString(std::ptr::null(), c"AssertionID".as_ptr(), K_CF_STRING_ENCODING_UTF8) };

        let n = count as usize;
        let mut keys = vec![std::ptr::null(); n];
        let mut vals = vec![std::ptr::null(); n];
        unsafe { CFDictionaryGetKeysAndValues(dict, keys.as_mut_ptr(), vals.as_mut_ptr()) };

        for i in 0..n {
            let Some(pid) = cf_to_i32(keys[i]) else { continue };
            if pid <= 1 || pid == self_pid {
                continue;
            }
            let arr = vals[i];
            if arr.is_null() || unsafe { CFGetTypeID(arr) != CFArrayGetTypeID() } {
                continue;
            }
            let exe_path = read_pid_path(pid);
            let raw_bundle = running_app_bundle_id(pid).unwrap_or_default();
            if is_ignored_process(&raw_bundle, &exe_path) {
                continue;
            }
            let app_id = resolve_parent_app_bundle_id(pid, &raw_bundle, &exe_path).unwrap_or(raw_bundle);
            if app_id.is_empty() || app_id == SELF_BUNDLE_ID {
                continue;
            }
            let arr_len = unsafe { CFArrayGetCount(arr) };
            for j in 0..arr_len {
                let item = unsafe { CFArrayGetValueAtIndex(arr, j) };
                if item.is_null() || unsafe { CFGetTypeID(item) != CFDictionaryGetTypeID() } {
                    continue;
                }
                let atype = cf_to_string(unsafe { CFDictionaryGetValue(item, k_type) }).unwrap_or_default();
                let aname = cf_to_string(unsafe { CFDictionaryGetValue(item, k_name) }).unwrap_or_default();
                match classify_media_assertion(&atype, &aname) {
                    MediaAssertion::None => continue,
                    MediaAssertion::Video if !active_ca_apps.contains(&app_id) => continue,
                    MediaAssertion::Audio | MediaAssertion::Video => {}
                }
                let aid = cf_to_i32(unsafe { CFDictionaryGetValue(item, k_id) }).unwrap_or(j as i32);
                out.push(ExternalStream {
                    key: format!("pm:{pid}:{app_id}:{aid}"),
                    pid,
                    app_id: app_id.clone(),
                });
            }
        }

        if !k_type.is_null() {
            unsafe { CFRelease(k_type) };
        }
        if !k_name.is_null() {
            unsafe { CFRelease(k_name) };
        }
        if !k_id.is_null() {
            unsafe { CFRelease(k_id) };
        }
        unsafe { CFRelease(dict) };
    }

    fn read_process_bundle_id(obj: u32) -> String {
        let mut cf_str: *const c_void = std::ptr::null();
        let mut sz = size_of::<*const c_void>() as u32;
        let baddr = AudioObjectPropertyAddress {
            selector: K_AUDIO_PROCESS_PROPERTY_BUNDLE_ID,
            scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
            element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
        };
        if unsafe { AudioObjectGetPropertyData(obj, &baddr, 0, std::ptr::null(), &mut sz, (&mut cf_str as *mut *const c_void).cast()) } != 0
            || cf_str.is_null()
        {
            return String::new();
        }
        let mut buf = [0 as c_char; 512];
        let ok = unsafe { CFStringGetCString(cf_str, buf.as_mut_ptr(), buf.len() as isize, K_CF_STRING_ENCODING_UTF8) };
        unsafe { CFRelease(cf_str) };
        if ok == 0 {
            return String::new();
        }
        unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned()
    }

    fn read_pid_path(pid: i32) -> String {
        let mut buf = [0u8; 2048];
        let len = unsafe { proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
        if len <= 0 {
            return String::new();
        }
        String::from_utf8_lossy(&buf[..len as usize]).into_owned()
    }

    fn parent_pid(pid: i32) -> Option<i32> {
        let mut info: ProcBsdInfo = unsafe { std::mem::zeroed() };
        let rc = unsafe { proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, (&mut info as *mut ProcBsdInfo).cast(), size_of::<ProcBsdInfo>() as i32) };
        if rc <= 0 {
            return None;
        }
        let ppid = info.pbi_ppid as i32;
        (ppid > 1 && ppid != pid).then_some(ppid)
    }

    fn running_app_bundle_id(pid: i32) -> Option<String> {
        let cls = AnyClass::get(c"NSRunningApplication")?;
        let app: *mut AnyObject = unsafe { msg_send![cls, runningApplicationWithProcessIdentifier: pid] };
        if app.is_null() {
            return None;
        }
        let bid: *mut NSString = unsafe { msg_send![app, bundleIdentifier] };
        if bid.is_null() {
            return None;
        }
        Some(unsafe { (&*bid).to_string() })
    }

    fn is_helper_bundle(id: &str) -> bool {
        let low = id.to_ascii_lowercase();
        low.contains(".helper") || low.starts_with("com.apple.webkit.") || low.ends_with(".plugincontainer")
    }

    fn resolve_parent_app_bundle_id(pid: i32, raw_bundle: &str, exe_path: &str) -> Option<String> {
        if !raw_bundle.is_empty() && !is_helper_bundle(raw_bundle) {
            return Some(raw_bundle.to_owned());
        }
        let mut cur = pid;
        for _ in 0..6 {
            let Some(ppid) = parent_pid(cur) else { break };
            if let Some(bid) = running_app_bundle_id(ppid)
                && !is_helper_bundle(&bid)
            {
                return Some(bid);
            }
            cur = ppid;
        }
        // Fallback: map Chromium/WebKit helper bundle/exe paths if parent exited or is launchd.
        if raw_bundle.starts_with("com.apple.WebKit.") {
            return Some("com.apple.Safari".to_owned());
        }
        if exe_path.contains("/Dia.app/") {
            return Some("company.thebrowser.dia".to_owned());
        }
        if exe_path.contains("/Arc.app/") {
            return Some("company.thebrowser.Browser".to_owned());
        }
        if exe_path.contains("/Google Chrome.app/") {
            return Some("com.google.Chrome".to_owned());
        }
        if exe_path.contains("/Brave Browser.app/") {
            return Some("com.brave.Browser".to_owned());
        }
        if exe_path.contains("/Microsoft Edge.app/") {
            return Some("com.microsoft.edgemac".to_owned());
        }
        None
    }

    pub fn pause_external_outputs(streams: &[ExternalStream]) {
        // Prefer idempotent kMRPause via MediaRemote first (never toggles back to playing).
        let mr_sent = send_mediaremote_pause();

        let mut seen = HashSet::new();
        let mut script_ok = false;
        for s in streams {
            if !s.app_id.is_empty() && seen.insert(s.app_id.clone()) {
                script_ok |= pause_via_applescript(&s.app_id);
            }
        }

        // Only fall back to the OS Play/Pause toggle media key when neither MediaRemote nor
        // AppleScript could pause the target (avoids toggling a paused Chromium tab back on
        // while its AudioService drains).
        if !mr_sent && !script_ok {
            std::thread::sleep(Duration::from_millis(240));
            if has_active_external() && can_post_media_key() {
                post_media_play_pause_key();
            }
        }
    }

    fn send_mediaremote_pause() -> bool {
        type MRMediaRemoteSendCommandFn = unsafe extern "C" fn(command: u32, user_info: *mut c_void) -> bool;
        let path = c"/System/Library/PrivateFrameworks/MediaRemote.framework/MediaRemote";
        let handle = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_LAZY) };
        if handle.is_null() {
            return false;
        }
        let sym = unsafe { libc::dlsym(handle, c"MRMediaRemoteSendCommand".as_ptr()) };
        if !sym.is_null() {
            let send: MRMediaRemoteSendCommandFn = unsafe { std::mem::transmute(sym) };
            // kMRPause = 1 (idempotent pause, never unpauses)
            let ok = unsafe { send(1, std::ptr::null_mut()) };
            log::debug!("audio focus: MRMediaRemoteSendCommand(Pause) -> {ok}");
            return ok;
        }
        false
    }

    fn pause_via_applescript(bundle_id: &str) -> bool {
        // Dia blocks AppleScript JavaScript unless launched with `--enable-applescript-javascript`
        // (error -10006), so skip iterating its tabs and rely on MediaRemote kMRPause.
        if bundle_id == "company.thebrowser.dia" {
            return false;
        }
        let is_chromium_js = matches!(
            bundle_id,
            "com.google.Chrome"
                | "com.google.Chrome.canary"
                | "company.thebrowser.Browser"
                | "com.brave.Browser"
                | "com.microsoft.edgemac"
                | "com.vivaldi.Vivaldi"
                | "com.operasoftware.Opera"
        );
        if is_chromium_js
            && SKIP_BROWSER_JS
                .get_or_init(|| Mutex::new(HashSet::new()))
                .lock()
                .ok()
                .is_some_and(|s| s.contains(bundle_id))
        {
            return false;
        }

        let script = match bundle_id {
            "com.apple.Music" | "com.spotify.client" | "com.apple.TV" => {
                format!(r#"tell application id "{bundle_id}" to if player state is playing then pause"#)
            }
            "org.videolan.vlc" => {
                r#"tell application id "org.videolan.vlc" to if playing then pause"#.to_owned()
            }
            "com.apple.QuickTimePlayerX" => {
                r#"tell application id "com.apple.QuickTimePlayerX" to pause documents"#.to_owned()
            }
            "com.apple.Safari" => {
                r#"tell application id "com.apple.Safari"
                    repeat with w in windows
                        repeat with t in tabs of w
                            try
                                do JavaScript "document.querySelectorAll('audio,video').forEach(e=>{if(!e.paused)e.pause();})" in t
                            end try
                        end repeat
                    end repeat
                end tell"#
                    .to_owned()
            }
            _ if is_chromium_js => {
                format!(
                    r#"tell application id "{bundle_id}"
                        repeat with w in windows
                            repeat with t in tabs of w
                                execute t javascript "document.querySelectorAll('audio,video').forEach(e=>{{if(!e.paused)e.pause();}})"
                            end repeat
                        end repeat
                    end tell"#
                )
            }
            _ => return false,
        };

        let Ok(mut child) = Command::new("osascript")
            .arg("-e")
            .arg(script)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            return false;
        };
        let deadline = Instant::now() + Duration::from_millis(900);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if !status.success() && is_chromium_js {
                        if let Ok(mut set) = SKIP_BROWSER_JS.get_or_init(|| Mutex::new(HashSet::new())).lock() {
                            set.insert(bundle_id.to_owned());
                        }
                    }
                    return status.success();
                }
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return false;
                }
            }
        }
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGPreflightPostEventAccess() -> bool;
        fn CGEventPost(tap: u32, event: *mut c_void);
    }

    fn can_post_media_key() -> bool {
        unsafe { CGPreflightPostEventAccess() }
    }

    fn post_media_play_pause_key() {
        // NSSystemDefined (14), subtype 8 (NX_SUBTYPE_AUX_CONTROL_BUTTONS),
        // NX_KEYTYPE_PLAY = 16, keyDown (0x0A << 8) then keyUp (0x0B << 8).
        let Some(cls) = AnyClass::get(c"NSEvent") else { return };
        for state in [0x0A00_i64, 0x0B00_i64] {
            let data1 = ((16_i64) << 16) | state;
            let ev: *mut AnyObject = unsafe {
                msg_send![
                    cls,
                    otherEventWithType: 14_usize,
                    location: objc2_foundation::NSPoint::new(0.0, 0.0),
                    modifierFlags: state as usize,
                    timestamp: 0.0_f64,
                    windowNumber: 0_isize,
                    context: std::ptr::null_mut::<c_void>(),
                    subtype: 8_i16,
                    data1: data1 as isize,
                    data2: -1_isize
                ]
            };
            if !ev.is_null() {
                let cg: *mut c_void = unsafe { msg_send![ev, CGEvent] };
                if !cg.is_null() {
                    // kCGHIDEventTap = 0
                    unsafe { CGEventPost(0, cg) };
                }
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod os {
    use std::process::{Command, Stdio};

    use super::ExternalStream;

    const OWN_BUS: &str = "org.mpris.MediaPlayer2.ytm_rs";

    pub fn has_active_external() -> bool {
        !active_external_outputs().is_empty()
    }

    pub fn active_external_outputs() -> Vec<ExternalStream> {
        let Ok(conn) = dbus::blocking::Connection::new_session() else {
            return Vec::new();
        };
        let proxy = conn.with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", std::time::Duration::from_millis(200));
        let Ok((names,)): Result<(Vec<String>,), _> = proxy.method_call("org.freedesktop.DBus", "ListNames", ()) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for name in names {
            if !name.starts_with("org.mpris.MediaPlayer2.") || name.starts_with(OWN_BUS) {
                continue;
            }
            let p = conn.with_proxy(&name, "/org/mpris/MediaPlayer2", std::time::Duration::from_millis(150));
            use dbus::blocking::stdintf::org_freedesktop_dbus::Properties;
            if let Ok(status) = p.get::<String>("org.mpris.MediaPlayer2.Player", "PlaybackStatus")
                && status == "Playing"
            {
                out.push(ExternalStream { key: name.clone(), pid: 0, app_id: name });
            }
        }
        out
    }

    pub fn pause_external_outputs(streams: &[ExternalStream]) {
        let Ok(conn) = dbus::blocking::Connection::new_session() else {
            return;
        };
        for s in streams {
            if s.app_id.starts_with("org.mpris.MediaPlayer2.") {
                let p = conn.with_proxy(&s.app_id, "/org/mpris/MediaPlayer2", std::time::Duration::from_millis(250));
                let _: Result<(), _> = p.method_call("org.mpris.MediaPlayer2.Player", "Pause", ());
            }
        }
        let _ = Command::new("playerctl")
            .args(["-a", "-i", "ytm_rs", "pause"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod os {
    use super::ExternalStream;

    pub fn has_active_external() -> bool {
        false
    }

    pub fn active_external_outputs() -> Vec<ExternalStream> {
        Vec::new()
    }

    pub fn pause_external_outputs(_streams: &[ExternalStream]) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(list: &[&str]) -> HashSet<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn pauses_external_on_play_and_pauses_app_when_external_starts_after_grace() {
        let mut state = MonitorState::new(true);
        let t0 = Instant::now();

        // External browser audio is already running when Muziz starts playing -> PauseExternal.
        assert_eq!(state.step(t0, None, Some(true), None, &keys(&["ca:100:dia"])), FocusAction::PauseExternal);

        // Immediately after (within PLAY_GRACE), lingering buffer does NOT trigger PauseApp.
        assert_eq!(state.step(t0 + Duration::from_millis(300), None, None, None, &keys(&["ca:100:dia"])), FocusAction::None);

        // External app stops draining.
        assert_eq!(state.step(t0 + Duration::from_millis(500), None, None, None, &keys(&[])), FocusAction::None);

        // After PLAY_GRACE, external audio starts again -> debounced 550ms -> PauseApp!
        let t1 = t0 + PLAY_GRACE + Duration::from_millis(50);
        assert_eq!(state.step(t1, None, None, None, &keys(&["ca:100:dia"])), FocusAction::None);
        assert_eq!(state.step(t1 + Duration::from_millis(300), None, None, None, &keys(&["ca:100:dia"])), FocusAction::None);
        assert_eq!(state.step(t1 + Duration::from_millis(560), None, None, None, &keys(&["ca:100:dia"])), FocusAction::PauseApp);

        // Doesn't keep firing once already paused/settled.
        state.on_app_paused();
        assert_eq!(state.step(t1 + Duration::from_millis(900), None, Some(false), None, &keys(&["ca:100:dia"])), FocusAction::None);
    }

    #[test]
    fn browser_resume_during_coreaudio_idle_tail_pauses_app_via_fresh_media_assertion() {
        let mut state = MonitorState::new(true);
        let t0 = Instant::now();

        // Dia plays YouTube: both CoreAudio AudioService and IOKit media assertion #1 are active.
        assert_eq!(
            state.step(t0, None, Some(true), None, &keys(&["ca:40330:dia", "pm:40265:dia:1"])),
            FocusAction::PauseExternal
        );

        // Pause stops YouTube immediately (assertion #1 drops), while Chromium AudioService keeps
        // CoreAudio output warm (`ca:40330:dia` stays present).
        assert_eq!(
            state.step(t0 + Duration::from_millis(400), None, None, None, &keys(&["ca:40330:dia"])),
            FocusAction::None
        );

        // User switches back to Dia and clicks Play on YouTube while AudioService is still warm:
        // Chromium acquires fresh assertion #2 -> Muziz pauses cleanly!
        let t1 = t0 + PLAY_GRACE + Duration::from_millis(50);
        assert_eq!(
            state.step(t1, None, None, None, &keys(&["ca:40330:dia", "pm:40265:dia:2"])),
            FocusAction::None
        );
        assert_eq!(
            state.step(t1 + Duration::from_millis(570), None, None, None, &keys(&["ca:40330:dia", "pm:40265:dia:2"])),
            FocusAction::PauseApp
        );
    }

    #[test]
    fn brief_notification_sound_does_not_pause_app() {
        let mut state = MonitorState::new(true);
        let t0 = Instant::now();
        assert_eq!(state.step(t0, None, Some(true), None, &keys(&[])), FocusAction::None);

        let t1 = t0 + PLAY_GRACE + Duration::from_millis(50);
        // 400ms sound burst stops before 550ms debounce.
        assert_eq!(state.step(t1, None, None, None, &keys(&["ca:555:discord"])), FocusAction::None);
        assert_eq!(state.step(t1 + Duration::from_millis(400), None, None, None, &keys(&[])), FocusAction::None);
        assert_eq!(state.step(t1 + Duration::from_millis(700), None, None, None, &keys(&[])), FocusAction::None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn telegram_and_messaging_apps_do_not_trigger_raw_coreaudio_pause() {
        assert!(os::is_chat_or_notification_app("ru.keepcoder.Telegram"));
        assert!(os::is_chat_or_notification_app("org.telegram.desktop"));
        assert!(os::is_chat_or_notification_app("com.vng.zalo"));
        assert!(os::is_chat_or_notification_app("com.apple.MobileSMS"));
        assert!(!os::is_chat_or_notification_app("com.google.Chrome"));
        assert!(!os::is_chat_or_notification_app("company.thebrowser.dia"));
        assert!(!os::is_chat_or_notification_app("com.spotify.client"));
    }

    #[test]
    fn disabled_or_suppressed_state_never_triggers_actions() {
        let mut state = MonitorState::new(false);
        let t0 = Instant::now();
        assert_eq!(state.step(t0, None, Some(true), None, &keys(&["1:spotify"])), FocusAction::None);

        assert_eq!(state.step(t0, Some(true), None, Some(true), &keys(&["1:spotify"])), FocusAction::None);
        assert_eq!(state.step(t0 + Duration::from_secs(3), None, None, None, &keys(&["1:spotify"])), FocusAction::None);
    }
}
