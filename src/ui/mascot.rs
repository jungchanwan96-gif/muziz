//! **Mochi Neon** — Muziz's interactive velvety neon cat mascot perched on the floating glass player dock.
//!
//! Ported 1-to-1 from the user's `music_app_neon_cat_mascot.html` design:
//! - Authentic brand palette (Cobalt `#3B66FF` -> Periwinkle `#94B8FF` -> White-Lavender `#F4ECFF`
//!   -> Lavender `#C49BFF` -> Pastel Pink `#F396D8`) per mood.
//! - All 15 Music Moods mapped live to Muziz player state, audio spectrum/beat energy, and macOS
//!   system volume/mute.
//! - All 12 Cute Actions running under strict **Single-Motion** rules: randomized automatically when
//!   paused/idle, plus instant impulse reactions to clicks, rapid skips, saving to library, and wake-up.
//! - Speech bubble appears **only** on hover or click so the player dock stays calm and clutter-free.

use std::collections::{HashMap, HashSet, VecDeque};
use std::f32::consts::{PI, TAU};
use std::path::PathBuf;
use std::cell::Cell;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use egui::{Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};

use crate::theme;

// ================================================================== Palette & Moods

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mood {
    Idle,
    Chill,
    Edm,
    Sad,
    Love,
    Sleep,
    Loading,
    Offline,
    Lyrics,
    Spatial,
    Dj,
    Disco,
    MaxVol,
    Shazam,
    DeepSleep,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CuteAction {
    Pet,
    Knead,
    Wash,
    Stretch,
    EarTwitch,
    Grumpy,
    Pounce,
    Starstruck,
    LeftPaw,
    RightPaw,
    BothPaws,
    SparkleEyes,
    Lightstick,
    PushCup,
    PuffUp,
    HeartEyes,
    CardboardBox,
    YarnBall,
    ToiletPaper,
    WaterfallCry,
    EatPizza,
    ChristmasTree,
    CozyScarf,
    HoldKnife,
    RainUmbrella,
    Confused,
    LowBattery,
    SoulBurn,
    SickBlanket,
    BubbleBath,
    ToiletTime,
    Fishbowl,
    PlayGuitar,
    PlayPiano,
    PlayDrums,
    PlayTrumpet,
}

/// Customizable iris color palette for Mochi's eyes (persisted in Muziz settings — 12 static + FollowSong).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum EyeColor {
    #[default]
    Gold,
    White,
    Emerald,
    Sapphire,
    Lavender,
    OddEye,
    Black,
    Ruby,
    Amber,
    Rose,
    Cyan,
    Silver,
    OddPinkCyan,
    OddEmeraldAmber,
    FollowSong,
}

/// Customizable cat-coat fur skins for Mochi (persisted in Muziz settings — 7 distinct breeds).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FurSkin {
    #[default]
    Black,
    Tuxedo,
    OrangeTabby,
    SilverTabby,
    Siamese,
    Calico,
    GreyWhite,
}

impl FurSkin {
    pub const ALL: [Self; 7] = [
        Self::Black,
        Self::Tuxedo,
        Self::OrangeTabby,
        Self::SilverTabby,
        Self::Siamese,
        Self::Calico,
        Self::GreyWhite,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Black => "black",
            Self::Tuxedo => "tuxedo",
            Self::OrangeTabby => "orange_tabby",
            Self::SilverTabby => "silver_tabby",
            Self::Siamese => "siamese",
            Self::Calico => "calico",
            Self::GreyWhite => "grey_white",
        }
    }

    pub fn from_key(s: &str) -> Self {
        match s {
            "tuxedo" => Self::Tuxedo,
            "orange_tabby" => Self::OrangeTabby,
            "silver_tabby" => Self::SilverTabby,
            "siamese" => Self::Siamese,
            "calico" => Self::Calico,
            "grey_white" => Self::GreyWhite,
            _ => Self::Black,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Black => "Mochi đen",
            Self::Tuxedo => "Tuxedo",
            Self::OrangeTabby => "Mướp vàng",
            Self::SilverTabby => "Mướp xám",
            Self::Siamese => "Mèo Xiêm",
            Self::Calico => "Tam thể",
            Self::GreyWhite => "Xám trắng",
        }
    }

    /// True when the fur immediately around Mochi's eyes & mouth is dark (white ink reads best).
    pub fn has_dark_face(self) -> bool {
        matches!(self, Self::Black | Self::Tuxedo | Self::Siamese)
    }

    /// Primary ink color for Mochi's mouth & closed-eye expressions.
    pub fn face_ink(self) -> Color32 {
        if self.has_dark_face() { Color32::WHITE } else { hex(0x261D1A) }
    }

    /// Secondary softer ink color for sleepy / sad lines on the face.
    pub fn soft_face_ink(self) -> Color32 {
        if self.has_dark_face() { hex(0xE6F0FF) } else { hex(0x463834) }
    }

    /// Matching forehead fur fill used for breed-aware helpers.
    #[allow(dead_code)]
    pub fn brow_fill(self) -> Color32 {
        match self {
            Self::Black => hex(0x04050C),
            Self::Tuxedo => hex(0x0A0C15),
            Self::OrangeTabby => hex(0xF69B2E),
            Self::SilverTabby => hex(0x98A0AD),
            Self::Siamese => hex(0x563D30),
            Self::Calico => hex(0xF8F4EE),
            Self::GreyWhite => hex(0x959DAA),
        }
    }

    /// `(paw_fur_fill, paw_outline_override, paw_pad_color)` for action paws.
    pub fn paw_colors(self, fallback_rim: Color32, fallback_pad: Color32) -> (Color32, Color32, Color32) {
        match self {
            Self::Black => (hex(0x04050C), fallback_rim, fallback_pad),
            Self::Tuxedo => (hex(0xF5F7FC), hex(0x252838), hex(0xF496BE)),
            Self::OrangeTabby => (hex(0xFFF6EA), hex(0xB85418), hex(0xF496BE)),
            Self::SilverTabby => (hex(0xF4F6FA), hex(0x4B5262), hex(0xF496BE)),
            Self::Siamese => (hex(0x4A3327), hex(0x2C1D16), hex(0xD88A9E)),
            Self::Calico => (hex(0xFAF7F2), hex(0x3D2C24), hex(0xF496BE)),
            Self::GreyWhite => (hex(0xF5F7FC), hex(0x525A6B), hex(0xF496BE)),
        }
    }
}

/// Paint a crisp circular fur-coat swatch preview for both the right-click popup and Settings.
pub fn paint_fur_swatch(painter: &egui::Painter, c: Pos2, r: f32, skin: FurSkin) {
    match skin {
        FurSkin::Black => {
            painter.circle_filled(c, r, hex(0x101322));
            painter.circle_stroke(c, r, Stroke::new(1.3, Color32::from_rgba_unmultiplied(210, 218, 255, 190)));
            painter.circle_filled(c + vec2(-r * 0.25, -r * 0.25), r * 0.22, Color32::from_rgba_unmultiplied(150, 170, 255, 120));
        }
        FurSkin::Tuxedo => {
            painter.circle_filled(c, r, hex(0x121521));
            // Lower white tuxedo bib arc
            let mut bib = Vec::with_capacity(14);
            for i in 0..=12 {
                let ang = 0.12 * PI + 0.76 * PI * (i as f32 / 12.0);
                bib.push(pos2(c.x + ang.cos() * r * 0.94, c.y + ang.sin() * r * 0.94));
            }
            bib.push(pos2(c.x, c.y + r * 0.08));
            painter.add(egui::Shape::convex_polygon(bib, hex(0xF5F7FC), Stroke::NONE));
            painter.circle_stroke(c, r, Stroke::new(1.1, Color32::from_rgba_unmultiplied(215, 222, 245, 165)));
        }
        FurSkin::OrangeTabby => {
            painter.circle_filled(c, r, hex(0xF89D32));
            let st = Stroke::new((r * 0.22).max(1.4), hex(0xB84A10));
            for dy in [-r * 0.36, 0.0, r * 0.36] {
                let half = (r * r - dy * dy).max(0.0).sqrt() * 0.78;
                painter.line_segment([pos2(c.x - half, c.y + dy), pos2(c.x + half, c.y + dy)], st);
            }
        }
        FurSkin::SilverTabby => {
            painter.circle_filled(c, r, hex(0x9AA2B0));
            let st = Stroke::new((r * 0.22).max(1.4), hex(0x393F4D));
            for dy in [-r * 0.36, 0.0, r * 0.36] {
                let half = (r * r - dy * dy).max(0.0).sqrt() * 0.78;
                painter.line_segment([pos2(c.x - half, c.y + dy), pos2(c.x + half, c.y + dy)], st);
            }
        }
        FurSkin::Siamese => {
            painter.circle_filled(c, r, hex(0xEEDDC2));
            // Classic chocolate-brown colorpoint center mask
            painter.circle_filled(c, r * 0.52, hex(0x4B3428));
            painter.circle_stroke(c, r, Stroke::new(1.0, Color32::from_rgba_unmultiplied(110, 82, 62, 160)));
        }
        FurSkin::Calico => {
            painter.circle_filled(c, r, hex(0xFAF6F0));
            // Orange left-upper patch + espresso right-lower patch clipped softly inside radius
            painter.circle_filled(c + vec2(-r * 0.34, -r * 0.26), r * 0.44, hex(0xF08724));
            painter.circle_filled(c + vec2(r * 0.34, r * 0.24), r * 0.44, hex(0x3E2A22));
            painter.circle_stroke(c, r, Stroke::new(1.1, Color32::from_rgba_unmultiplied(120, 105, 96, 150)));
        }
        FurSkin::GreyWhite => {
            painter.circle_filled(c, r, hex(0x959DAA));
            let mut white_half = Vec::with_capacity(14);
            for i in 0..=12 {
                let ang = 0.05 * PI + 0.90 * PI * (i as f32 / 12.0);
                white_half.push(pos2(c.x + ang.cos() * r * 0.96, c.y + ang.sin() * r * 0.96));
            }
            painter.add(egui::Shape::convex_polygon(white_half, hex(0xF5F7FC), Stroke::NONE));
            painter.circle_stroke(c, r, Stroke::new(1.0, Color32::from_rgba_unmultiplied(200, 208, 224, 140)));
        }
    }
}

impl EyeColor {
    /// The 14 static circular swatches shown in the 2×7 grid (matching the 7 fur skins above).
    pub const STATIC_SWATCHES: [Self; 14] = [
        Self::Gold,
        Self::White,
        Self::Emerald,
        Self::Sapphire,
        Self::Lavender,
        Self::Black,
        Self::OddEye,
        Self::Ruby,
        Self::Amber,
        Self::Rose,
        Self::Cyan,
        Self::Silver,
        Self::OddPinkCyan,
        Self::OddEmeraldAmber,
    ];

    #[allow(dead_code)]
    pub const ALL: [Self; 15] = [
        Self::Gold,
        Self::White,
        Self::Emerald,
        Self::Sapphire,
        Self::Lavender,
        Self::Black,
        Self::OddEye,
        Self::Ruby,
        Self::Amber,
        Self::Rose,
        Self::Cyan,
        Self::Silver,
        Self::OddPinkCyan,
        Self::OddEmeraldAmber,
        Self::FollowSong,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Gold => "gold",
            Self::White => "white",
            Self::Emerald => "emerald",
            Self::Sapphire => "sapphire",
            Self::Lavender => "lavender",
            Self::OddEye => "odd_eye",
            Self::Black => "black",
            Self::Ruby => "ruby",
            Self::Amber => "amber",
            Self::Rose => "rose",
            Self::Cyan => "cyan",
            Self::Silver => "silver",
            Self::OddPinkCyan => "odd_pink_cyan",
            Self::OddEmeraldAmber => "odd_emerald_amber",
            Self::FollowSong => "follow_song",
        }
    }

    pub fn from_key(s: &str) -> Self {
        match s {
            "white" => Self::White,
            "emerald" => Self::Emerald,
            "sapphire" => Self::Sapphire,
            "lavender" => Self::Lavender,
            "odd_eye" => Self::OddEye,
            "black" => Self::Black,
            "ruby" => Self::Ruby,
            "amber" => Self::Amber,
            "rose" => Self::Rose,
            "cyan" => Self::Cyan,
            "silver" => Self::Silver,
            "odd_pink_cyan" => Self::OddPinkCyan,
            "odd_emerald_amber" => Self::OddEmeraldAmber,
            "follow_song" => Self::FollowSong,
            _ => Self::Gold,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Gold => "Vàng mật ong",
            Self::White => "Trắng tinh",
            Self::Emerald => "Xanh ngọc",
            Self::Sapphire => "Xanh biển",
            Self::Lavender => "Hồng tím",
            Self::OddEye => "Xanh / Vàng",
            Self::Black => "Đen tuyền",
            Self::Ruby => "Đỏ hồng ngọc",
            Self::Amber => "Cam hổ phách",
            Self::Rose => "Hồng đào",
            Self::Cyan => "Xanh băng",
            Self::Silver => "Bạc ánh trăng",
            Self::OddPinkCyan => "Hồng / Xanh băng",
            Self::OddEmeraldAmber => "Lục bảo / Cam",
            Self::FollowSong => "Theo bài hát",
        }
    }

    #[allow(dead_code)]
    pub fn next(self) -> Self {
        match self {
            Self::Gold => Self::White,
            Self::White => Self::Emerald,
            Self::Emerald => Self::Sapphire,
            Self::Sapphire => Self::Lavender,
            Self::Lavender => Self::Black,
            Self::Black => Self::OddEye,
            Self::OddEye => Self::Ruby,
            Self::Ruby => Self::Amber,
            Self::Amber => Self::Rose,
            Self::Rose => Self::Cyan,
            Self::Cyan => Self::Silver,
            Self::Silver => Self::OddPinkCyan,
            Self::OddPinkCyan => Self::OddEmeraldAmber,
            Self::OddEmeraldAmber => Self::FollowSong,
            Self::FollowSong => Self::Gold,
        }
    }

    /// Returns `((left_iris, left_glow), (right_iris, right_glow))` for static presets.
    pub fn colors(self) -> ((Color32, Color32), (Color32, Color32)) {
        self.resolve_colors(None)
    }

    /// Resolve iris & glow colors, dynamically harmonizing with `song_accent` when `FollowSong` is active.
    pub fn resolve_colors(self, song_accent: Option<Color32>) -> ((Color32, Color32), (Color32, Color32)) {
        match self {
            Self::Gold => ((hex(0xFFD046), hex(0xFFB62E)), (hex(0xFFD046), hex(0xFFB62E))),
            Self::White => ((Color32::WHITE, hex(0xB8C8FF)), (Color32::WHITE, hex(0xB8C8FF))),
            Self::Emerald => ((hex(0x4DE8A8), hex(0x28C484)), (hex(0x4DE8A8), hex(0x28C484))),
            Self::Sapphire => ((hex(0x5CC8FF), hex(0x3B98FF)), (hex(0x5CC8FF), hex(0x3B98FF))),
            Self::Lavender => ((hex(0xE598FF), hex(0xC268FF)), (hex(0xE598FF), hex(0xC268FF))),
            Self::OddEye => ((hex(0x5CC8FF), hex(0x3B98FF)), (hex(0xFFD046), hex(0xFFB62E))),
            Self::Black => ((hex(0x0A0B14), hex(0xDCE4FF)), (hex(0x0A0B14), hex(0xDCE4FF))),
            Self::Ruby => ((hex(0xFF4D6D), hex(0xE6244D)), (hex(0xFF4D6D), hex(0xE6244D))),
            Self::Amber => ((hex(0xFF9436), hex(0xFF6A14)), (hex(0xFF9436), hex(0xFF6A14))),
            Self::Rose => ((hex(0xFF8AC8), hex(0xF058AA)), (hex(0xFF8AC8), hex(0xF058AA))),
            Self::Cyan => ((hex(0x4CF2FF), hex(0x18C8E8)), (hex(0x4CF2FF), hex(0x18C8E8))),
            Self::Silver => ((hex(0xD8DFEC), hex(0x98A6C4)), (hex(0xD8DFEC), hex(0x98A6C4))),
            Self::OddPinkCyan => ((hex(0xFF7EC6), hex(0xF04EA8)), (hex(0x4CF2FF), hex(0x18C8E8))),
            Self::OddEmeraldAmber => ((hex(0x4DE8A8), hex(0x28C484)), (hex(0xFF9838), hex(0xFF6A14))),
            Self::FollowSong => {
                let base = song_accent.unwrap_or(hex(0xFFD046));
                let iris = theme::lerp_color(base, Color32::WHITE, 0.14);
                ((iris, base), (iris, base))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Eyes {
    Round,
    Chill,
    Edm,
    Sad,
    Love,
    Sleep,
    Offline,
    Glance,
    Spatial,
    Grumpy,
    Pounce,
    Starstruck,
    Startled,
    DiscoShades,
    KaraokeOpen,
    KaraokeSoul,
    SparkleBig,
    HeartSparkle,
    WaterfallCry,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mouth {
    W,
    Open,
    Sad,
    Sleep,
    Wavy,
    SingO,
    KaraokeO,
    KaraokeSmile,
    Grumpy,
    Wail,
}

#[derive(Clone, Copy)]
struct MoodSpec {
    eyes: Eyes,
    mouth: Mouth,
    blush: bool,
    rim: [Color32; 5],
    belly: [Color32; 3],
    glow: Color32,
}

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb(((rgb >> 16) & 0xFF) as u8, ((rgb >> 8) & 0xFF) as u8, (rgb & 0xFF) as u8)
}

fn mood_spec(m: Mood) -> MoodSpec {
    match m {
        Mood::Idle => MoodSpec {
            eyes: Eyes::Round,
            mouth: Mouth::W,
            blush: false,
            rim: [hex(0x3B66FF), hex(0x94B8FF), hex(0xF4ECFF), hex(0xC49BFF), hex(0xF396D8)],
            belly: [hex(0x5E8BFF), hex(0xFFFFFF), hex(0xFFB7E4)],
            glow: hex(0x9D6BFF),
        },
        Mood::Chill => MoodSpec {
            eyes: Eyes::Chill,
            mouth: Mouth::W,
            blush: false,
            rim: [hex(0x3B66FF), hex(0x5E8BFF), hex(0x94B8FF), hex(0x9D6BFF), hex(0xC49BFF)],
            belly: [hex(0x3B66FF), hex(0x94B8FF), hex(0xC49BFF)],
            glow: hex(0x5E8BFF),
        },
        Mood::Edm => MoodSpec {
            eyes: Eyes::Edm,
            mouth: Mouth::Open,
            blush: false,
            rim: [hex(0x3B66FF), hex(0x94B8FF), hex(0xFFFFFF), hex(0xF396D8), hex(0xFFB7E4)],
            belly: [hex(0x5E8BFF), hex(0xFFFFFF), hex(0xF396D8)],
            glow: hex(0xF396D8),
        },
        Mood::Sad => MoodSpec {
            eyes: Eyes::Sad,
            mouth: Mouth::Sad,
            blush: true,
            rim: [hex(0x1E3A8A), hex(0x3B66FF), hex(0x5E8BFF), hex(0x94B8FF), hex(0x4F46E5)],
            belly: [hex(0x1E3A8A), hex(0x5E8BFF), hex(0x3B66FF)],
            glow: hex(0x3B66FF),
        },
        Mood::Love => MoodSpec {
            eyes: Eyes::Love,
            mouth: Mouth::Open,
            blush: true,
            rim: [hex(0x9D6BFF), hex(0xC49BFF), hex(0xFFFFFF), hex(0xFFB7E4), hex(0xF396D8)],
            belly: [hex(0xC49BFF), hex(0xFFFFFF), hex(0xF396D8)],
            glow: hex(0xF396D8),
        },
        Mood::Sleep => MoodSpec {
            eyes: Eyes::Sleep,
            mouth: Mouth::Sleep,
            blush: false,
            rim: [hex(0x1E1B4B), hex(0x4C1D95), hex(0x9D6BFF), hex(0xC49BFF), hex(0x6D28D9)],
            belly: [hex(0x312E81), hex(0x9D6BFF), hex(0x7C3AED)],
            glow: hex(0x9D6BFF),
        },
        Mood::Loading => MoodSpec {
            eyes: Eyes::Round,
            mouth: Mouth::W,
            blush: false,
            rim: [hex(0x3B66FF), hex(0x5E8BFF), hex(0xF4ECFF), hex(0x94B8FF), hex(0x9D6BFF)],
            belly: [hex(0x3B66FF), hex(0xF4ECFF), hex(0x9D6BFF)],
            glow: hex(0x94B8FF),
        },
        Mood::Offline => MoodSpec {
            eyes: Eyes::Offline,
            mouth: Mouth::Wavy,
            blush: false,
            rim: [hex(0x334155), hex(0x475569), hex(0x94B8FF), hex(0x64748B), hex(0x334155)],
            belly: [hex(0x334155), hex(0x64748B), hex(0x475569)],
            glow: hex(0x64748B),
        },
        Mood::Lyrics => MoodSpec {
            eyes: Eyes::KaraokeOpen,
            mouth: Mouth::KaraokeO,
            blush: true,
            rim: [hex(0x3B66FF), hex(0x7B8CFF), hex(0xB98BFF), hex(0xF396D8), hex(0xFFFFFF)],
            belly: [hex(0x5E8BFF), hex(0xFFFFFF), hex(0xFFA6D6)],
            glow: hex(0xC49BFF),
        },
        Mood::Spatial => MoodSpec {
            eyes: Eyes::Spatial,
            mouth: Mouth::W,
            blush: false,
            rim: [hex(0x2D5BFF), hex(0x7B8CFF), hex(0xB98BFF), hex(0xFFA6D6), hex(0x7B8CFF)],
            belly: [hex(0x2D5BFF), hex(0xB98BFF), hex(0x7B8CFF)],
            glow: hex(0x7B8CFF),
        },
        Mood::Dj => MoodSpec {
            eyes: Eyes::Edm,
            mouth: Mouth::Open,
            blush: false,
            rim: [hex(0x2D5BFF), hex(0x7B8CFF), hex(0xFFFFFF), hex(0xFFA6D6), hex(0x2D5BFF)],
            belly: [hex(0x2D5BFF), hex(0xFFFFFF), hex(0xFFA6D6)],
            glow: hex(0xFFA6D6),
        },
        Mood::Disco => MoodSpec {
            eyes: Eyes::DiscoShades,
            mouth: Mouth::Open,
            blush: false,
            rim: [hex(0x3B66FF), hex(0x94B8FF), hex(0xFFFFFF), hex(0xC49BFF), hex(0xF396D8)],
            belly: [hex(0x3B66FF), hex(0xC49BFF), hex(0xF396D8)],
            glow: hex(0xC49BFF),
        },
        Mood::MaxVol => MoodSpec {
            eyes: Eyes::Edm,
            mouth: Mouth::Wavy,
            blush: false,
            rim: [hex(0x2D5BFF), hex(0xFFFFFF), hex(0xFFA6D6), hex(0xFFFFFF), hex(0xB98BFF)],
            belly: [hex(0x7B8CFF), hex(0xFFFFFF), hex(0xFFA6D6)],
            glow: hex(0xFFA6D6),
        },
        Mood::Shazam => MoodSpec {
            eyes: Eyes::Startled,
            mouth: Mouth::Wavy,
            blush: false,
            rim: [hex(0x2D5BFF), hex(0x7B8CFF), hex(0xFFFFFF), hex(0xB98BFF), hex(0x7B8CFF)],
            belly: [hex(0x2D5BFF), hex(0xFFFFFF), hex(0xB98BFF)],
            glow: hex(0x7B8CFF),
        },
        Mood::DeepSleep => MoodSpec {
            eyes: Eyes::Sleep,
            mouth: Mouth::Sleep,
            blush: false,
            rim: [hex(0x1E1B4B), hex(0x4C1D95), hex(0xB98BFF), hex(0x7B8CFF), hex(0x312E81)],
            belly: [hex(0x1E1B4B), hex(0xB98BFF), hex(0x4C1D95)],
            glow: hex(0xB98BFF),
        },
    }
}

fn action_duration(a: CuteAction) -> f64 {
    match a {
        CuteAction::Pet => 1.0,
        CuteAction::Knead => 2.75,
        CuteAction::Wash => 2.55,
        CuteAction::Stretch => 2.55,
        CuteAction::EarTwitch => 1.15,
        CuteAction::Grumpy => 2.25,
        CuteAction::Pounce => 2.25,
        CuteAction::Starstruck => 1.95,
        CuteAction::LeftPaw => 1.15,
        CuteAction::RightPaw => 1.15,
        CuteAction::BothPaws => 1.45,
        CuteAction::SparkleEyes => 2.65,
        CuteAction::Lightstick => 3.45,
        CuteAction::PushCup => 3.55,
        CuteAction::PuffUp => 2.35,
        CuteAction::HeartEyes => 2.85,
        CuteAction::CardboardBox => 3.65,
        CuteAction::YarnBall => 3.55,
        CuteAction::ToiletPaper => 3.45,
        CuteAction::WaterfallCry => 3.45,
        CuteAction::EatPizza => 3.45,
        CuteAction::ChristmasTree => 3.85,
        CuteAction::CozyScarf => 3.55,
        CuteAction::HoldKnife => 3.15,
        CuteAction::RainUmbrella => 4.25,
        CuteAction::Confused => 3.25,
        CuteAction::LowBattery => 3.65,
        CuteAction::SoulBurn => 3.35,
        CuteAction::SickBlanket => 3.85,
        CuteAction::BubbleBath => 4.05,
        CuteAction::ToiletTime => 4.05,
        CuteAction::Fishbowl => 3.75,
        CuteAction::PlayGuitar => 4.45,
        CuteAction::PlayPiano => 4.45,
        CuteAction::PlayDrums => 4.45,
        CuteAction::PlayTrumpet => 4.45,
    }
}

fn mood_speech_lines(m: Mood) -> &'static [&'static str] {
    match m {
        Mood::Idle => &[
            "Bật một bài mở không khí đi nè ♪",
            "Đang chờ giai điệu tiếp theo đây~",
            "Hôm nay muốn nghe gì nào?",
            "Ngồi nghe cùng bạn bất cứ lúc nào ✦",
            "Thử một bài lạ tai xem sao?",
            "Trống trơn quá, lên nhạc đi thôi ♪",
            "Cần nhạc nhẹ hay nhạc cháy đây?",
            "Mochi sẵn sàng nghe cùng rồi nè~",
            "Chọn bài tủ đi, mình ngồi gật gù cho",
            "Yên ắng thế này hơi nhớ tiếng nhạc...",
        ],
        Mood::Chill => &[
            "Nhịp này nghe êm ru luôn ✦",
            "Giai điệu trôi nhẹ thật dễ chịu~",
            "Đúng kiểu nhạc ngồi thư giãn luôn ♫",
            "Đoạn này nghe cuốn mà không bị gắt",
            "Vibe này hợp để thả trôi suy nghĩ~",
            "Gật gù theo nhịp này thích ghê ♪",
            "Nghe bài này thấy đầu óc nhẹ hẳn",
            "Màu nhạc này ấm áp thật sự ✦",
            "Cứ đều đều êm thế này là mê rồi~",
            "Gu nhạc của bạn tinh tế đó nha ♫",
        ],
        Mood::Edm => &[
            "Drop xuống căng đét luôn!! ♪",
            "Bass đập rung cả sàn rồi kìa!!",
            "Đoạn này lên nhịp cực cháy ✦",
            "Không ngồi yên nổi với beat này!",
            "Nhịp trống vào gọn gàng quá đã!!",
            "Cao trào tới rồi, quẩy theo thôi ♫",
            "Năng lượng đoạn này bùng nổ thật!",
            "Beat này nghe tỉnh cả người luôn!!",
            "Căng nhịp lên nào, cháy quá đi ✦",
            "Đoạn drop này nghe nổi da gà luôn!",
        ],
        Mood::Sad => &[
            "Đoạn này nghe chậm mà thấm ghê...",
            "Cứ nghe từ từ, có Mochi ngồi cạnh ♥",
            "Giai điệu buồn mà đẹp lạ lùng...",
            "Nghe câu này thấy lòng chùng xuống xíu",
            "Nhạc nhẹ thế này hợp lúc suy tư lắm",
            "Giọng hát đoạn này da diết thật sự...",
            "Để âm nhạc ôm lấy tâm trạng chút nhé ♥",
            "Một chút lắng đọng cũng cần thiết mà~",
            "Càng nghe càng thấy thấm từng nốt...",
            "Yên lặng nghe hết đoạn này nha...",
        ],
        Mood::Love => &[
            "Thả tim chuẩn không cần chỉnh ♥",
            "Bài này xứng đáng vào danh sách tủ!",
            "Gu đỉnh thật, lưu lại nghe hoài luôn ♥",
            "Mochi cũng kết bài này lắm đó ✦",
            "Tim đập theo nhạc luôn rồi nè ♥",
            "Thêm một bài ruột vào bộ sưu tập~",
            "Nghe là biết bạn thích ngay mà ♥",
            "Cất kỹ bài này nha, nghe cực dính!",
            "Đúng tần số rồi đó, duyệt liền ♥",
            "Prrrr~ bài này nghe hoài không chán ✦",
        ],
        Mood::Sleep => &[
            "Hơi buồn ngủ rồi đó... zZz",
            "Êm quá, Mochi chợp mắt chút nha...",
            "Ngủ ngon nhé, khi nào cần cứ gọi~",
            "Mắt díp lại rồi... zZ",
            "Cuộn tròn lại nghỉ xíu đây...",
            "Yên bình quá, dễ ngủ thật sự...",
        ],
        Mood::Loading => &[
            "Đang kéo giai điệu về, chờ xíu nha...",
            "Sắp lên nhạc rồi nè ✦",
            "Đợi một nhịp nhé, đang tải bài...",
            "Mạng hơi chậm xíu, sắp xong rồi~",
            "Chuẩn bị vào nhạc đây...",
        ],
        Mood::Offline => &[
            "Mất kết nối rồi, kiểm tra mạng nha!",
            "Wi-Fi đi đâu mất tiêu rồi ấy...",
            "Chưa có mạng, nghe tạm nhạc đã tải nhé",
            "Kết nối lại để lên nhạc tiếp nào~",
            "Sóng rớt mất rồi, đợi mạng về nha!",
        ],
        Mood::Lyrics => &[
            "Đoạn lời này nghe thấm thật sự ♪",
            "Hát nhẩm theo điệp khúc nào~",
            "Câu này viết hay quá chừng ✦",
            "Thuộc đoạn này chưa, hát cùng đi ♪",
            "Vừa nghe vừa đọc lời mới thấy đã~",
            "Điệp khúc tới rồi, lên giọng nào ♫",
            "Ca từ bài này chạm đúng tim luôn",
            "Đọc lời mới thấy bài này sâu sắc ghê",
            "Ngân nga theo điệu này thích thật~",
            "Hát cùng Mochi một đoạn đi nào ♪",
        ],
        Mood::Spatial => &[
            "Âm thanh mở rộng ra khắp phòng luôn ✦",
            "Nghe tiếng nhạc cụ tách bạch hẳn ra~",
            "Không gian âm thanh sâu và thoáng ghê!",
            "Cảm giác như đang ngồi giữa sân khấu ✦",
            "Độ nổi khối nghe đã tai thật sự~",
            "Âm thanh vòm làm bài này lên tầm mới!",
            "Nghe trong trẻo và rộng mở quá đi~",
            "Từng lớp nhạc hiện lên rõ mồn một ✦",
            "Đắm mình vào không gian này thôi~",
            "Hiệu ứng vòm nghe nổi da gà luôn!",
        ],
        Mood::Dj => &[
            "Lên bàn xoay chà đĩa cực mượt ✦",
            "Đoạn chuyển nhịp đúng bài DJ luôn!",
            "Cắt beat gọn quá, nghe cuốn thật ♫",
            "Xoẹt xoẹt theo nhịp trống nào!!",
            "Mix đoạn này nghe dính không rời tai!",
            "Tay chà đĩa không kịp nghỉ luôn ✦",
            "Nhịp dồn dập nghe đã quá đi!!",
            "Không khí sôi động hẳn lên rồi nè ♫",
            "Set nhạc này lên mood cực nhanh!",
            "Đẩy tempo lên nào, cháy sàn luôn ✦",
        ],
        Mood::Disco => &[
            "Đeo kính lên đèn cầu Disco luôn ✦",
            "Sàn nhảy lấp lánh quá, boogie thôi ♪",
            "Nhịp funky này lắc theo cực dính ♫",
            "Ánh đèn disco xoay mượt thật sự ✦",
            "Lên đồ sáng rực quẩy hết nấc nào!",
            "Nhún vai theo nhịp này không dừng nổi ♪",
            "Groove này nghe là muốn nhảy liền~",
            "Cầu pha lê quay đều, mood lên cực đỉnh ✦",
            "Chất disco retro này đỉnh quá đi ♫",
            "Đèn sân khấu bật rồi, phiêu thôi nào!",
        ],
        Mood::MaxVol => &[
            "Âm lượng trên 70% rồi, coi chừng đau tai nha!",
            "Hơi to rồi đó, hạ nhẹ xuống cho êm tai~",
            "Bass rung cả tai nghe luôn rồi kìa!",
            "Nghe to đã thật nhưng nhớ bảo vệ tai nhé ♥",
            "Độ lớn này là hết nấc luôn rồi đó!",
            "Giảm nhẹ một hai nấc nghe vẫn phê mà~",
            "Rung cả bàn luôn rồi sen ơi!",
            "To quá trời, Mochi cụp tai lại đây > <",
        ],
        Mood::Shazam => &[
            "Để Mochi dò tìm bài này cho nha ✦",
            "Đang bắt sóng giai điệu, giữ yên xíu...",
            "Đang lùng sục kho nhạc tìm đúng bài~",
            "Hình như sắp thấy tên bài rồi đó!",
            "Gõ tiếp đi, Mochi đang lọc kết quả nè ✦",
            "Để tai mèo bắt nhanh cho bạn nhé~",
            "Nghe quen quen, sắp nhận ra rồi!",
            "Đang quét nhanh toàn bộ nguồn nhạc...",
        ],
        Mood::DeepSleep => &[
            "Khò khò... ngủ say mất rồi...",
            "Đang mơ thấy toàn nhạc hay... zZz",
            "Cuộn tròn thành cục bông ngủ say...",
            "Ngủ sâu quá, chạm nhẹ là dậy nha...",
        ],
    }
}

fn action_speech_lines(a: CuteAction) -> &'static [&'static str] {
    match a {
        CuteAction::Pet => &[
            "Prrrr... vuốt êm quá đi ♥",
            "Thích nhất lúc được xoa đầu luôn~",
            "Meow~ cảm ơn nha, dễ chịu ghê ♥",
            "Êm quá, cho thêm cái nữa đi ✦",
            "Đang vui lại càng vui hơn nữa~",
            "Chạm nhẹ thế này là tan chảy liền ♥",
            "Prrrr... nạp đầy năng lượng rồi nè!",
            "Có bạn ngồi nghe chung vui quá~",
        ],
        CuteAction::Knead => &[
            "Prrrr... đang nhào bánh mì nè~",
            "Nhào bột chậm rãi theo điệu nhạc",
            "Chỗ này êm tay thật sự luôn~",
            "Làm mẻ bánh mì nghe nhạc cho chill",
            "Nhịp nhào bột đều như đánh trống vậy~",
        ],
        CuteAction::Wash => &[
            "Rửa mặt gọn gàng cho xinh xắn ✦",
            "Chăm chút nhan sắc giữa giờ nghỉ~",
            "Sạch sẽ tinh tươm rồi nghe nhạc tiếp",
            "Mèo đẹp là phải hay rửa mặt nha ✦",
            "Vuốt lại bộ râu cho ngay ngắn nào~",
        ],
        CuteAction::Stretch => &[
            "Ưỡn lưng một cái cho đỡ mỏi~",
            "Vươn vai nạp lại năng lượng nào ✦",
            "Bạn cũng duỗi vai chút cho đỡ mỏi nha!",
            "Căng người ra thấy thoải mái hẳn~",
            "Giãn cơ xíu rồi quẩy tiếp!",
        ],
        CuteAction::EarTwitch => &[
            "Ủa có tiếng gì vừa vang lên vậy?",
            "Tai mèo bắt sóng cực nhạy luôn ✦",
            "Vừa nghe thấy động tĩnh gì đó nha~",
            "Lên nhạc lại rồi hả, nghe nè!",
            "Dỏng tai lên nghe kỹ xem sao~",
        ],
        CuteAction::Grumpy => &[
            "Skip nhanh quá, chưa kịp nghe điệp khúc!",
            "Qua bài liên tục vậy, khó tính ghê > <",
            "Hứ, mới mở mấy giây đã đổi rồi!",
            "Chưa chọn được bài hợp mood hả?",
            "Dỗi xíu thôi, tìm được bài hay nhớ dừng nha!",
            "Bấm qua nhanh làm Mochi chóng mặt luôn!",
        ],
        CuteAction::Pounce => &[
            "Thấy con trỏ rồi nha... chuẩn bị vồ!",
            "Lắc người lấy đà... pặc! Trượt mất rồi~",
            "Con trỏ chạy nhanh quá đi mất!",
            "Đứng yên cho Mochi bắt coi nào ✦",
            "Trò rượt chuột này vui ghê~",
        ],
        CuteAction::Starstruck => &[
            "Đã lưu gọn vào thư viện rồi nha ✦",
            "Thêm một viên ngọc vào kho nhạc ♥",
            "Gu nhạc quá đỉnh, giữ kỹ bài này!",
            "Thư viện ngày càng chất lượng luôn ✦",
            "Lưu liền tay, mai mốt mở nghe lại!",
            "Mắt sáng rực luôn, chọn quá chuẩn ♥",
        ],
        CuteAction::LeftPaw => &[
            "Khều nhẹ một cái coi nào~",
            "Bộp bộp~ thanh nhạc này êm tay ghê ✦",
            "Chạm nhẹ nút nhạc xíu nha ♪",
            "Bắt được chấm sáng rồi nè!",
        ],
        CuteAction::RightPaw => &[
            "Vẫy tay chào bạn một cái nè~",
            "Gõ nhịp bên phải cho đều beat ♪",
            "Chọt nhẹ một phát xem sao ✦",
            "Tay phải nhanh như chớp luôn!",
        ],
        CuteAction::BothPaws => &[
            "Vỗ nhịp hai tay theo nhạc luôn!! ♪",
            "Bongo cat phiên bản Mochi nè ✦",
            "Hoan hô!! Bài này quá đỉnh luôn ♥",
            "Đập tay hai cái cổ vũ nào~",
        ],
        CuteAction::SparkleEyes => &[
            "Nhìn Mochi nè, có dễ thương không? ✦",
            "Mắt long lanh xin thêm cái vuốt đầu nè ♥",
            "Cho Mochi nghe thêm một bài tủ nữa đi nha~ ✦",
            "Đôi mắt này không nỡ từ chối đâu nè ♥",
        ],
        CuteAction::Lightstick => &[
            "Lên lightstick quẩy hết mình thôi!! ✦",
            "Concert tại gia cháy quá sen ơi!! ♪",
            "Quơ lightstick cổ vũ idol bài này nè ♥",
            "Sân khấu sáng rực luôn rồi đó!! ♫",
        ],
        CuteAction::PushCup => &[
            "Ủa... cái ly tự rớt đó, không phải Mochi nha~",
            "Nhích nhẹ một xíu thôi mà nó rớt mất tiêu...",
            "Quy luật trọng lực hoạt động tốt lắm sen ơi ✦",
            "Hihi tay Mochi trượt nhẹ cái ly rồi~",
        ],
        CuteAction::PuffUp => &[
            "Á!! Xù hết cả bộ lông lên rồi nè!!",
            "Hết hồn luôn, biến thành cục bông gai!!",
            "Đừng làm Mochi giật mình chứ > <",
            "Phồng to gấp đôi để ra oai nè!!",
        ],
        CuteAction::HeartEyes => &[
            "Trời ơi mê chữ ê kéo dài luôn ♥",
            "Ánh mắt hình trái tim dành cho bài này nè ♥",
            "Đỉnh nóc kịch trần luôn sen ơi!! ✦",
            "Tim Mochi tan chảy mất rồi ♥",
        ],
        CuteAction::CardboardBox => &[
            "Hộp giấy vừa khít luôn, chỗ này của Mochi nha~",
            "Thấy hộp là phải chui vô liền, bản năng mèo ✦",
            "Ú òa! Ngồi trong hộp nghe nhạc êm lắm nè ♪",
            "Đừng ai giành cái hộp này của Mochi nha~",
        ],
        CuteAction::YarnBall => &[
            "Cuộn len tròn xoe vờn thích quá đi!! ✦",
            "Đợi xíu, Mochi sắp bắt được sợi len rồi~",
            "Lăn qua lăn lại chơi len vui ghê ♥",
            "Quấn một vòng cho ấm bụng nào~",
        ],
        CuteAction::ToiletPaper => &[
            "Hứ... ai bày cuộn giấy ra bẫy Mochi vậy?!",
            "Bị quấn như cuộn sushi rồi, gỡ ra mau!!",
            "Không vui đâu nha, Mochi bị kẹt rồi > <",
            "Nhìn mặt Mochi là biết đang dỗi lắm nha...",
        ],
        CuteAction::WaterfallCry => &[
            "Hu hu hu... khóc trôi cả thanh nhạc rồi!!",
            "Bài này thấm quá khóc thành sông luôn T_T",
            "Nước mắt tuôn như thác rồi sen ơi...",
            "Oa oa oa... ôm Mochi một cái đi mà!!",
        ],
        CuteAction::EatPizza => &[
            "Nham nham~ pizza phô mai ngon xỉu luôn!!",
            "Vừa nghe nhạc vừa gặm pizza là chân ái ✦",
            "Cho Mochi ăn nốt miếng này rồi nghe tiếp nha~",
            "Ngon quá trời, rớt cả vụn bánh luôn rồi ♥",
        ],
        CuteAction::ChristmasTree => &[
            "Biến hình thành cây thông nhấp nháy nè!! ✦",
            "Đèn chớp lung linh đón không khí lễ hội luôn~",
            "Mochi làm ngôi sao sáng nhất thanh nhạc nha ★",
            "Lấp lánh chưa nè, bật nhạc vui lên đi sen ơi ♥",
        ],
        CuteAction::CozyScarf => &[
            "Quấn khăn len ấm áp quá đi mất~ ♥",
            "Trời se lạnh quấn khăn nghe nhạc là hết bài ✦",
            "Khăn len sọc cam này hợp với Mochi ghê~",
            "Ấm cúng quá, chỉ muốn cuộn tròn ở đây thôi ♥",
        ],
        CuteAction::HoldKnife => &[
            "Bật nhạc hay lên... Mochi nói nhẹ thôi nha...",
            "Ủa định bỏ đi không cho Mochi ăn pate hả?",
            "Ánh mắt này chỉ muốn nhắc sen nghe thêm bài nữa ✦",
            "Đừng có bấm tắt nhạc nha... Mochi đang cầm đồ đó!",
        ],
        CuteAction::RainUmbrella => &[
            "Trời mưa rồi, bung ô ra nghe nhạc cho chill nè ♪",
            "Mưa rơi tí tách hợp với giai điệu này quá...",
            "Lại đây trú mưa chung dưới ô với Mochi nha ♥",
            "Nghe tiếng mưa rơi thấy lòng dịu lại hẳn~",
        ],
        CuteAction::Confused => &[
            "Ủa... chuyện gì vừa xảy ra vậy trời?!",
            "Não Mochi đang bị rối như cuộn chỉ rồi nè...",
            "Hả?! Khoan đã, để Mochi load lại chút xíu!",
            "Bối rối quá đi mất, đầu toàn dấu hỏi thôi~",
        ],
        CuteAction::LowBattery => &[
            "Hết pin rồi... Mochi đang ở mức 1% năng lượng...",
            "Sập nguồn rồi sen ơi, sạc gấp bằng một bài nhạc đi~",
            "Mochi tan chảy ra thanh nhạc luôn rồi nè...",
            "Pin đỏ chót rồi, cho Mochi nằm xẹp chút nha...",
        ],
        CuteAction::SoulBurn => &[
            "Ngoài mặt bình tĩnh chứ trong lòng bốc hỏa rồi đó!!",
            "Nóng máu xuất hồn luôn rồi nè!! > <",
            "Mochi vẫn cười dịu dàng... còn linh hồn thì đang cháy!!",
            "Cẩn thận nha, lửa giận đang bùng lên phía sau đó!",
        ],
        CuteAction::SickBlanket => &[
            "Hắt xì~ Mochi hơi cảm rồi, đắp mền run cầm cập...",
            "Lạnh quá trời ơi, cuộn mền nghe nhạc cho đỡ mệt...",
            "Cho Mochi trùm chăn chút xíu nha sen ơi ♥",
            "Run rẩy quá... bật bài gì ấm áp sưởi ấm Mochi đi~",
        ],
        CuteAction::BubbleBath => &[
            "Tắm bồn bọt xà phòng thơm phức luôn nè~ ✦",
            "Quấn khăn tắm thư giãn cùng vịt vàng cực chill ♥",
            "Vừa ngâm bồn vừa nghe nhạc chuẩn spa 5 sao ♪",
            "Bong bóng xà phòng bay lung linh thích ghê~",
        ],
        CuteAction::ToiletTime => &[
            "Đang bận việc đại sự, đừng nhìn Mochi nha!!",
            "Ngồi giải quyết nỗi buồn tranh thủ lướt điện thoại xíu~",
            "Have a good time! Cho Mochi xin 5 phút riêng tư nhé ✦",
            "Góc yên tĩnh nhất để lướt điện thoại là đây nè~",
        ],
        CuteAction::Fishbowl => &[
            "Mèo là chất lỏng, vừa khít cái bể cá luôn nè ✦",
            "Ngồi trong bể cá ngắm ra ngoài cũng chill phết~",
            "Ủa cá đâu hết rồi? Thôi Mochi làm cá vậy ♥",
            "Ép đệm chân lên mặt kính chào sen nè~",
        ],
        CuteAction::PlayGuitar => &[
            "Lên dây đàn guitar cháy hết sân khấu luôn!! ⚡",
            "Đoạn riff guitar này cuốn quá, để Mochi solo!! 🎸",
            "Rock & Roll baby!! Quẩy banh nóc thôi sen ơi ✦",
            "Nghe tiếng đàn gảy tới đâu là cháy tới đó ♪",
        ],
        CuteAction::PlayPiano => &[
            "Lướt nhẹ phím piano theo giai điệu du dương nè ♪",
            "Bongo Mochi phiên bản nghệ sĩ dương cầm ✦",
            "Giai điệu êm quá, để Mochi đệm đàn cho nghe nha ♥",
            "Từng nốt phím vang lên nghe chill xỉu luôn~",
        ],
        CuteAction::PlayDrums => &[
            "Đập trống giữ nhịp cực căng luôn nè!! 🥁",
            "Bùm chát bùm chát!! Nhịp beat này đã quá trời ♪",
            "Chơi dàn trống theo đoạn drop cháy khét lẹt ✦",
            "Gõ cymbal rần rần cho không khí bùng nổ lên nào!!",
        ],
        CuteAction::PlayTrumpet => &[
            "Thổi kèn jazz phiêu quá trời luôn nè!! 🎺",
            "Lên tiếng kèn đồng cho bài này thêm sang chảnh ✦",
            "Đeo tai nghe thổi kèn cực chất luôn sen ơi ♪",
            "Giai điệu kèn này nghe phát là muốn lắc lư liền~",
        ],
    }
}

/// Overall semantic + musical vibe of the current track (computed once per song/lyrics update).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SongVibe {
    SadBallad,
    ChillGroove,
    UpbeatParty,
}

/// Party/Climax animation flavor rotated across high-energy drops & groovy tracks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PartyStyle {
    Edm,
    Dj,
    Disco,
}

impl PartyStyle {
    fn to_mood(self) -> Mood {
        match self {
            Self::Edm => Mood::Edm,
            Self::Dj => Mood::Dj,
            Self::Disco => Mood::Disco,
        }
    }
}

/// Speech bubble verbosity mode configurable from Mochi's right-click menu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SpeechMode {
    /// Only speaks at meaningful breakpoints (greeting, vibe shift, favorite/replay, first drop,
    /// milestones, and direct user actions) + hover/click.
    Smart,
    /// Only speaks when directly hovered or clicked.
    TouchOnly,
    /// Speech bubble disabled.
    Off,
}

#[allow(dead_code)]
impl SpeechMode {
    fn next(self) -> Self {
        match self {
            Self::Smart => Self::TouchOnly,
            Self::TouchOnly => Self::Off,
            Self::Off => Self::Smart,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Smart => "Thoại: Thông minh",
            Self::TouchOnly => "Thoại: Khi chạm",
            Self::Off => "Thoại: Tắt",
        }
    }
}

/// Primary musical instrument cue detected from track metadata, genre & lyrics
/// so Mochi automatically performs the matching instrument animation during playback.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TrackInstrument {
    #[default]
    None,
    Dj,
    Guitar,
    Piano,
    Drums,
    Trumpet,
}

/// Detect the best-matching musical instrument for the active track (`Dj`, `Guitar`, `Piano`, `Drums`, `Trumpet`).
pub fn detect_track_instrument(
    title: &str,
    artist: &str,
    album: &str,
    intel: Option<&TrackIntel>,
) -> TrackInstrument {
    let meta = format!(
        "{} {} {} {}",
        title.to_lowercase(),
        artist.to_lowercase(),
        album.to_lowercase(),
        intel.map(|i| i.genre.to_lowercase()).unwrap_or_default()
    );

    const TRUMPET_KW: &[&str] = &[
        "trumpet", "saxophone", "sax ", " sax", "brass", "kèn", "jazz", "swing",
        "big band", "bossa", "ska", "smooth jazz", "horn", "chet baker",
        "miles davis", "kenny g", "louis armstrong", "laufey", "frank sinatra",
    ];
    const PIANO_KW: &[&str] = &[
        "piano", "dương cầm", "keyboard", "synth", "classical", "sonata",
        "nocturne", "chopin", "beethoven", "mozart", "debussy", "yiruma",
        "joe hisaishi", "ghibli", "lofi", "lo-fi", "instrumental", "nhạc không lời",
        "ost", "soundtrack", "ballad",
    ];
    const GUITAR_KW: &[&str] = &[
        "guitar", "rock", "metal", "punk", "acoustic", "unplugged", "grunge",
        "alternative", "indie", "country", "blues", "folk", "riff", "band",
        "ngọt", "cá hồi hoang", "bức tường", "chillies", "linkin park",
        "queen", "nirvana", "arctic monkeys", "coldplay", "radiohead",
        "john mayer", "ed sheeran", "green day", "metallica", "ac/dc",
    ];
    const DRUMS_KW: &[&str] = &[
        "drum", "trống", "dnb", "drum & bass", "drum and bass", "percussion",
        "breakbeat", "hip-hop", "hip hop", "rap", "trap", "drill", "boom bap",
        "phonk", "cypher", "beatbox", "đen vâu", "binz", "karik", "wowy",
        "mck", "tlinh", "hieuthuhai", "eminem", "kendrick", "travis scott",
    ];
    const DJ_KW: &[&str] = &[
        "dj ", " dj", "remix", "vinahouse", "edm", "house", "techno", "trance",
        "dubstep", "club", "nonstop", "mashup", "rave", "festival", "electronic",
        "electro", "alan walker", "martin garrix", "avicii", "calvin harris",
        "david guetta", "tiesto", "tiësto", "marshmello", "masew", "touliver",
        "slimv", "hoaprox",
    ];

    if TRUMPET_KW.iter().any(|kw| meta.contains(kw)) {
        return TrackInstrument::Trumpet;
    }
    if DJ_KW.iter().any(|kw| meta.contains(kw)) {
        return TrackInstrument::Dj;
    }
    if GUITAR_KW.iter().any(|kw| meta.contains(kw)) {
        return TrackInstrument::Guitar;
    }
    if DRUMS_KW.iter().any(|kw| meta.contains(kw)) {
        return TrackInstrument::Drums;
    }
    if PIANO_KW.iter().any(|kw| meta.contains(kw)) {
        return TrackInstrument::Piano;
    }
    TrackInstrument::None
}

/// Detect whether the playing song is rain-related from its title, album, or synced lyrics
/// so Mochi can automatically open `CuteAction::RainUmbrella` ("cầm ô che mưa rơi") in context.
pub fn detect_rain_track(
    title: &str,
    album: &str,
    lyrics: Option<&crate::lyrics::Lyrics>,
) -> bool {
    const RAIN_KEYWORDS: &[&str] = &[
        "mưa",
        "cơn mưa",
        "trời mưa",
        "mùa mưa",
        "mưa rơi",
        "mưa bay",
        "chiều mưa",
        "đêm mưa",
        "làn mưa",
        "hạt mưa",
        "ngày mưa",
        "sau cơn mưa",
        "rain",
        "rainy",
        "raining",
        "raindrop",
        "drizzle",
        "downpour",
        "umbrella",
        "monsoon",
        "thunderstorm",
    ];
    let head = format!("{} {}", title, album).to_lowercase();
    if RAIN_KEYWORDS.iter().any(|kw| head.contains(kw)) {
        return true;
    }
    if let Some(l) = lyrics {
        let mut rain_hits = 0usize;
        for line in l.lines.iter().take(44) {
            let low = line.text.to_lowercase();
            if RAIN_KEYWORDS.iter().any(|kw| low.contains(kw)) {
                rain_hits += 1;
                if rain_hits >= 2 {
                    return true;
                }
            }
        }
    }
    false
}

fn fnv1a_str(s: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    h
}

fn shorten_display(s: &str, max_chars: usize) -> String {
    let trimmed = s.trim();
    let count = trimmed.chars().count();
    if count <= max_chars {
        trimmed.to_owned()
    } else {
        let mut out: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// Official track genre + studio BPM + loudness fetched asynchronously from Apple Music (iTunes) & Deezer,
/// cached permanently on disk so each track is resolved at most once ever.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TrackIntel {
    #[serde(default)]
    pub genre: String,
    #[serde(default)]
    pub bpm: f32,
    #[serde(default)]
    pub gain: f32,
}

fn clean_search_term(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut depth = 0u32;
    for ch in raw.chars() {
        match ch {
            '(' | '[' | '【' => depth += 1,
            ')' | ']' | '】' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    let lowered = out.replace('|', " ").replace(" - ", " ");
    lowered.split_whitespace().collect::<Vec<_>>().join(" ")
}

async fn fetch_itunes_genre(http: &reqwest::Client, query: &str) -> Option<String> {
    let resp = http
        .get("https://itunes.apple.com/search")
        .query(&[("term", query), ("entity", "song"), ("limit", "3")])
        .timeout(Duration::from_secs(4))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let v: serde_json::Value = resp.json().await.ok()?;
    let results = v.get("results")?.as_array()?;
    for item in results {
        if let Some(g) = item.get("primaryGenreName").and_then(|x| x.as_str())
            && !g.trim().is_empty()
        {
            return Some(g.trim().to_owned());
        }
    }
    None
}

async fn fetch_deezer_bpm_gain(http: &reqwest::Client, query: &str) -> Option<(f32, f32)> {
    let resp = http
        .get("https://api.deezer.com/search/track")
        .query(&[("q", query), ("limit", "1")])
        .timeout(Duration::from_secs(4))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let v: serde_json::Value = resp.json().await.ok()?;
    let id = v.get("data")?.as_array()?.first()?.get("id")?.as_u64()?;
    let detail = http
        .get(format!("https://api.deezer.com/track/{id}"))
        .timeout(Duration::from_secs(4))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let dv: serde_json::Value = detail.json().await.ok()?;
    let bpm = dv.get("bpm").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
    let gain = dv.get("gain").and_then(|x| x.as_f64()).unwrap_or(-9.0) as f32;
    Some((bpm, gain))
}

fn load_intel_disk(path: &std::path::Path) -> HashMap<u64, TrackIntel> {
    let Ok(bytes) = std::fs::read(path) else { return HashMap::new() };
    let Ok(str_map) = serde_json::from_slice::<HashMap<String, TrackIntel>>(&bytes) else {
        return HashMap::new();
    };
    str_map
        .into_iter()
        .filter_map(|(k, v)| k.parse::<u64>().ok().map(|id| (id, v)))
        .collect()
}

fn save_intel_disk(path: &std::path::Path, map: &HashMap<u64, TrackIntel>) {
    let mut str_map: HashMap<String, &TrackIntel> = HashMap::with_capacity(map.len().min(2000));
    for (k, v) in map.iter().take(2000) {
        str_map.insert(k.to_string(), v);
    }
    if let Ok(json) = serde_json::to_vec(&str_map) {
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

/// Tier-1 + Cloud Intel Song Vibe Analyzer:
/// Fuses Title/Artist/Album + Iconic Genre Atlas + Loaded Lyrics + Synced Word Cadence
/// + Official Apple Music `primaryGenreName` + Official Deezer studio `bpm` & `gain`.
/// Returns `(SongVibe, score, disco_affinity, preferred_party_style)`.
pub fn analyze_song_vibe(
    title: &str,
    artist: &str,
    album: &str,
    lyrics: Option<&crate::lyrics::Lyrics>,
    intel: Option<&TrackIntel>,
) -> (SongVibe, f32, bool, PartyStyle) {
    const DISCO_CUES: &[&str] = &[
        "disco", "funk", "funky", "boogie", "groovy", "groove", "nu-disco",
        "city pop", "citypop", "synthpop", "dancefloor", "retro", "80s", "70s",
        "roller", "mirrorball", "saturday night", "vũ trường", "khiêu vũ",
        // Iconic Disco / Funk / Nu-Disco / City-Pop artists & signature tracks
        "bee gees", "abba", "boney m", "modern talking", "earth, wind", "earth wind",
        "daft punk", "purple disco", "jamiroquai", "silk sonic", "nile rodgers",
        "donna summer", "gloria gaynor", "kool & the gang", "dua lipa", "bruno mars",
        "parcels", "tatsuro yamashita", "miki matsubara", "mariya takeuchi",
        "stayin' alive", "staying alive", "dancing queen", "rasputin", "daddy cool",
        "get lucky", "uptown funk", "levitating", "blinding lights", "plastic love",
        "boogie wonderland", "september", "treasure", "24k magic", "say so",
        "about damn time", "kiss me more", "ymca", "funkytown", "super freak",
        "cheryl lynn", "sister sledge", "village people", "kc and the sunshine",
        "cơn mưa ngang qua", "hãy trao cho anh", "see tình", "bùa yêu", "để mị nói cho mà nghe",
    ];
    const SAD_ARTISTS_AND_STRONG: &[&str] = &[
        "ballad", "sad", "lonely", "heartbreak", "tears", "crying", "goodbye",
        "buồn", "khóc", "nước mắt", "chia tay", "cô đơn", "tổn thương", "tan vỡ",
        "đau lòng", "nhớ em", "nhớ anh", "một mình", "lạc lõng", "xa em", "xa anh",
        "giá như", "hối tiếc", "vỡ tan", "lặng lẽ", "sầu", "xót xa", "tuyệt vọng",
        "đánh mất", "rời xa", "chẳng còn", "người cũ", "thất tình", "lạ lùng",
        "tháng tư là lời nói dối", "nàng thơ", "chúng ta của hiện tại",
        "vũ.", "hà anh tuấn", "mr. siro", "trung quân", "bùi anh tuấn", "hương tràm",
        "khắc việt", "phan mạnh quỳnh", "thùy chi", "quân a.p", "đức phúc",
        "adele", "sam smith", "lewis capaldi", "joji", "cigarettes after sex", "lana del rey",
    ];
    const SAD_SOFT: &[&str] = &[
        "acoustic", "piano", "unplugged", "slowed", "reverb", "rain", "midnight",
        "melancholy", "nostalgia", "broken", "sorry", "miss you", "without you",
        "hurt", "pain", "fade", "ghost", "empty", "alone", "cry", "memories",
        "mưa", "đêm", "muộn", "lặng", "nhẹ nhàng", "suy", "tâm trạng", "hoài niệm",
        "kỷ niệm", "mùa đông", "thu cuối", "cơn mưa", "giấc mơ", "chậm lại", "lạc",
        "quên", "đau", "nhớ", "xa", "buông", "tiếc", "lạnh",
    ];
    const PARTY_STRONG: &[&str] = &[
        "remix", "vinahouse", "edm", "house", "techno", "dubstep", "hardstyle",
        "club", "nonstop", "rave", "festival", "phonk", "trap", "drill", "cypher",
        "hype", "party", "dance", "dj ", " dj", "quẩy", "bùng nổ", "lên nóc",
        "sôi động", "bắt nhịp", "hyperpop", "electro", "bounce", "mashup",
        "alan walker", "martin garrix", "avicii", "calvin harris", "david guetta",
        "tiësto", "tiesto", "marshmello", "skrillex", "zedd", "hardwell", "armin van buuren",
        "illenium", "peggy gou", "fisher", "masew", "touliver", "hoaprox", "slimv",
    ];
    const PARTY_SOFT: &[&str] = &[
        "rap", "hip hop", "hip-hop", "synthwave", "rock", "metal",
        "punk", "bass", "drop", "beat", "fire", "lit", "turn up", "tonight", "shake",
        "jump", "boom", "bang", "slay", "flex", "swag", "run it", "hands up", "move",
        "cháy", "nhảy", "cuồng nhiệt", "rực rỡ", "bay lên", "bật nhạc", "nhịp đập",
    ];
    const CHILL_CUES: &[&str] = &[
        "lofi", "lo-fi", "chill", "jazz", "bossa", "r&b", "soul", "indie", "coffee",
        "study", "sleep", "ambient", "sunset", "breeze", "thư giãn", "êm đềm",
    ];

    let meta = format!("{} {} {}", title.to_lowercase(), artist.to_lowercase(), album.to_lowercase());
    let mut score = 0.0f32;
    let mut chill_hits = 0u32;
    let mut disco_affinity = false;
    let mut prefer_dj = false;

    for kw in DISCO_CUES {
        if meta.contains(kw) {
            disco_affinity = true;
            score += 2.8;
        }
    }
    for kw in SAD_ARTISTS_AND_STRONG {
        if meta.contains(kw) {
            score -= 2.6;
        }
    }
    for kw in SAD_SOFT {
        if meta.contains(kw) {
            score -= 1.15;
        }
    }
    for kw in PARTY_STRONG {
        if meta.contains(kw) {
            score += 3.0;
            if *kw == "remix" || *kw == "vinahouse" || *kw == "dj " || *kw == " dj" || *kw == "nonstop" || *kw == "mashup" {
                prefer_dj = true;
            }
        }
    }
    for kw in PARTY_SOFT {
        if meta.contains(kw) {
            score += 1.35;
        }
    }
    for kw in CHILL_CUES {
        if meta.contains(kw) {
            chill_hits += 1;
        }
    }

    // Fuse Official Cloud Genre + Studio BPM + Loudness (highest authority when available!).
    if let Some(ti) = intel {
        let g = ti.genre.to_lowercase();
        let bpm = ti.bpm;
        let gain = ti.gain;

        if g.contains("disco") || g.contains("funk") || g.contains("boogie") || g.contains("motown") {
            disco_affinity = true;
            score += 4.2;
        } else if g.contains("dance") || g.contains("electronic") || g.contains("house") || g.contains("techno") || g.contains("trance") || g.contains("club") {
            score += 3.4;
            if (108.0..=125.0).contains(&bpm) && !prefer_dj {
                disco_affinity = true;
            }
        } else if g.contains("hip-hop") || g.contains("rap") {
            if bpm <= 0.0 || bpm >= 92.0 {
                score += 2.2;
                prefer_dj = true;
            }
        } else if g.contains("singer/songwriter") || g.contains("acoustic") || g.contains("classical") || g.contains("folk") || g.contains("ballad") || g.contains("soundtrack") || g.contains("easy listening") || g.contains("ambient") {
            score -= 2.6;
        } else if g.contains("jazz") || g.contains("r&b") || g.contains("soul") || g.contains("indie") {
            if (108.0..=128.0).contains(&bpm) && gain >= -9.0 {
                disco_affinity = true;
                score += 2.2;
            } else {
                chill_hits += 1;
            }
        }

        if bpm > 0.0 {
            if bpm <= 88.0 && !disco_affinity {
                score -= 2.2;
            } else if (110.0..=130.0).contains(&bpm) && gain >= -9.4 && score > -1.8 {
                score += 2.0;
                if g.contains("pop") || g.contains("dance") || g.contains("disco") || g.contains("funk") || g.is_empty() {
                    disco_affinity = true;
                }
            } else if bpm > 130.0 && gain >= -9.2 && score > -1.5 {
                score += 2.4;
            }
        }
    }

    if let Some(lyr) = lyrics {
        let mut lyr_score = 0.0f32;
        let mut total_words = 0usize;
        let mut min_ms = i32::MAX;
        let mut max_ms = 0i32;
        for line in &lyr.lines {
            if line.instrumental || line.text.trim().is_empty() {
                continue;
            }
            let lower = line.text.to_lowercase();
            total_words += lower.split_whitespace().count();
            if line.start > 0 {
                min_ms = min_ms.min(line.start);
                max_ms = max_ms.max(line.start + line.dur.max(0));
            }
            for kw in SAD_ARTISTS_AND_STRONG {
                if lower.contains(kw) {
                    lyr_score -= 0.70;
                }
            }
            for kw in SAD_SOFT {
                if lower.contains(kw) {
                    lyr_score -= 0.28;
                }
            }
            for kw in PARTY_STRONG {
                if lower.contains(kw) {
                    lyr_score += 0.85;
                }
            }
            for kw in PARTY_SOFT {
                if lower.contains(kw) {
                    lyr_score += 0.35;
                }
            }
            for kw in ["disco", "dancefloor", "boogie", "groove", "dancing queen", "stayin' alive"] {
                if lower.contains(kw) {
                    disco_affinity = true;
                    lyr_score += 1.2;
                }
            }
        }
        score += lyr_score.clamp(-3.5, 3.5);

        if total_words >= 20 && max_ms > min_ms + 20_000 {
            let mins = (max_ms - min_ms) as f32 / 60_000.0;
            let wpm = total_words as f32 / mins;
            if wpm < 36.0 && !disco_affinity {
                score -= 1.15;
            } else if wpm > 82.0 {
                score += 1.35;
            }
        }
    }

    if chill_hits > 0 && !disco_affinity {
        score *= 0.45;
    }

    let vibe = if disco_affinity && score >= 0.4 {
        SongVibe::UpbeatParty
    } else if score <= -1.65 {
        SongVibe::SadBallad
    } else if score >= 1.65 {
        SongVibe::UpbeatParty
    } else {
        SongVibe::ChillGroove
    };

    let preferred = if disco_affinity {
        PartyStyle::Disco
    } else if prefer_dj {
        PartyStyle::Dj
    } else {
        PartyStyle::Edm
    };

    (vibe, score, disco_affinity, preferred)
}

// ================================================================== Particles & Runtime State

#[derive(Clone, Copy)]
struct Particle {
    text: &'static str,
    color: Color32,
    born: f64,
    lifetime: f64,
    x_norm: f32, // 0..1 across cat width
    y_norm: f32, // 0..1 across cat height
    dx_end: f32,
    rise_px: f32,
    sway_amp: f32,
    sway_phase: f32,
    size_px: f32,
    teardrop: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MusicPhase {
    Soft,
    Normal,
    Climax,
}

#[derive(Clone, Copy)]
pub struct Signals {
    pub playing: bool,
    pub buffering: bool,
    pub offline: bool,
    pub searching: bool,
    pub shazam_listening: bool,
    pub lyrics_open: bool,
    pub spatial_or_ai: bool,
    pub sleep_timer_on: bool,
    pub track_id_hash: u64,
    pub bass_energy: f32,
    pub mid_energy: f32,
    pub high_energy: f32,
    pub overall_energy: f32,
    pub local_hour: i32,
    pub is_late_night: bool,
    pub window_focused: bool,
    pub user_interacted: bool,
    /// Optional poster-matched rim accent when user enables "Viền Mochi theo màu bài hát".
    pub poster_rim: Option<Color32>,
    /// Dominant accent color of the currently playing song's cover/poster (used by `EyeColor::FollowSong`).
    pub song_accent: Option<Color32>,
}

/// Critically/underdamped 2nd-order harmonic spring-damper for organic Cat Cursor weight,
/// anticipation, follow-through, ear bounce, and traveling-wave tail motion.
#[derive(Clone, Copy, Default, Debug)]
struct Spring1D {
    val: f32,
    vel: f32,
}

impl Spring1D {
    fn new(v: f32) -> Self {
        Self { val: v, vel: 0.0 }
    }

    fn snap(&mut self, v: f32) {
        self.val = v;
        self.vel = 0.0;
    }

    fn step(&mut self, target: f32, omega: f32, zeta: f32, dt: f32) {
        let steps = ((dt * 120.0).ceil() as usize).clamp(1, 6);
        let h = dt / steps as f32;
        let k = omega * omega;
        let c = 2.0 * zeta * omega;
        for _ in 0..steps {
            let acc = k * (target - self.val) - c * self.vel;
            self.vel += acc * h;
            self.val += self.vel * h;
        }
    }
}

/// Cat Cursor physical blink patterns: natural single blink, curious quick double-blink,
/// and warm slow affectionate "cat kiss" blink.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BlinkKind {
    Single,
    Double,
    SlowAffectionate,
}

/// Physical 2nd-order eyelid blink engine modeled after Cat Cursor & real feline biomechanics:
/// - Fast snap-close (`omega = 54`), brief closed hold, slower elastic spring reopen (`omega = 23, zeta = 0.68`)
///   with a subtle wide-open rebound.
/// - Natural left/right micro-asymmetry (`12–20 ms` stagger).
/// - Random variety: single, quick double-blink, and affectionate slow blink (with subtle ear dip & head nod).
/// - Gaze-saccade reflex blink when the pointer jumps rapidly across the screen.
#[derive(Clone, Copy, Debug)]
struct BlinkPhysics {
    lid_l: Spring1D,
    lid_r: Spring1D,
    kind: BlinkKind,
    active: bool,
    started_at: f64,
    stagger_r: f64,
    second_blink_pending: bool,
    second_blink_at: f64,
    next_blink_at: f64,
    prev_look_x: f32,
    prev_look_y: f32,
    last_saccade_blink_at: f64,
    /// Soft 0..1 envelope active during a slow affectionate blink for gentle ear/head follow-through.
    slow_env: f32,
}

impl Default for BlinkPhysics {
    fn default() -> Self {
        Self {
            lid_l: Spring1D::new(0.0),
            lid_r: Spring1D::new(0.0),
            kind: BlinkKind::Single,
            active: false,
            started_at: 0.0,
            stagger_r: 0.015,
            second_blink_pending: false,
            second_blink_at: 0.0,
            next_blink_at: 0.0,
            prev_look_x: 0.0,
            prev_look_y: 0.0,
            last_saccade_blink_at: -10.0,
            slow_env: 0.0,
        }
    }
}

impl BlinkPhysics {
    fn trigger(&mut self, kind: BlinkKind, now: f64, stagger_r: f64) {
        self.kind = kind;
        self.active = true;
        self.started_at = now;
        self.stagger_r = stagger_r;
        self.second_blink_pending = kind == BlinkKind::Double;
        self.second_blink_at = if kind == BlinkKind::Double { now + 0.24 } else { 0.0 };
    }

    fn is_moving(&self) -> bool {
        self.active
            || self.second_blink_pending
            || self.lid_l.val.abs() > 0.012
            || self.lid_r.val.abs() > 0.012
            || self.lid_l.vel.abs() > 0.08
            || self.lid_r.vel.abs() > 0.08
    }

    fn lid_targets(kind: BlinkKind, elapsed: f32) -> (f32, f32, f32, bool) {
        match kind {
            BlinkKind::Single | BlinkKind::Double => {
                if elapsed < 0.0 {
                    (0.0, 24.0, 0.72, false)
                } else if elapsed < 0.052 {
                    // Crisp rapid upper-eyelid closure
                    (1.0, 54.0, 0.86, false)
                } else if elapsed < 0.084 {
                    // Brief tactile closed hold
                    (1.0, 36.0, 0.92, false)
                } else if elapsed < 0.28 {
                    // Slower elastic reopen with gentle ~4% wide-eye rebound
                    (0.0, 23.0, 0.66, false)
                } else {
                    (0.0, 24.0, 0.78, true)
                }
            }
            BlinkKind::SlowAffectionate => {
                if elapsed < 0.0 {
                    (0.0, 18.0, 0.80, false)
                } else if elapsed < 0.19 {
                    // Dreamy unhurried cat-kiss close
                    (1.0, 15.5, 0.92, false)
                } else if elapsed < 0.37 {
                    // Cozy closed pause
                    (1.0, 20.0, 0.95, false)
                } else if elapsed < 0.78 {
                    // Warm soft reopen
                    (0.0, 13.0, 0.76, false)
                } else {
                    (0.0, 18.0, 0.85, true)
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn step(
        &mut self,
        now: f64,
        dt: f32,
        can_blink: bool,
        calm_mood: bool,
        hovered: bool,
        look_x: f32,
        look_y: f32,
        rand_fn: &mut impl FnMut() -> f32,
    ) {
        let dt_s = dt.clamp(0.001, 0.05);

        // 1. Saccade-coupled reflexive blink when cursor gaze shifts quickly across the screen.
        let gaze_jump = (look_x - self.prev_look_x).hypot(look_y - self.prev_look_y);
        self.prev_look_x = look_x;
        self.prev_look_y = look_y;
        if can_blink
            && !self.active
            && gaze_jump > 0.22
            && now - self.last_saccade_blink_at > 2.2
            && rand_fn() < 0.65
        {
            self.last_saccade_blink_at = now;
            let stag = 0.011 + rand_fn() as f64 * 0.009;
            self.trigger(BlinkKind::Single, now, stag);
        }

        // 2. Second blink in a quick curious Double-Blink sequence.
        if can_blink && self.second_blink_pending && now >= self.second_blink_at {
            self.second_blink_pending = false;
            self.active = true;
            self.kind = BlinkKind::Single;
            self.started_at = now;
            self.stagger_r = 0.010 + rand_fn() as f64 * 0.008;
        }

        // 3. Autonomous Cat Cursor blink cadence (single 66%, double 18%, slow cat-kiss 16%).
        if self.next_blink_at == 0.0 {
            self.next_blink_at = now + 2.2 + rand_fn() as f64 * 2.6;
        }
        if now >= self.next_blink_at {
            if can_blink && !self.active && !self.second_blink_pending {
                let roll = rand_fn();
                let slow_thresh = if hovered && calm_mood { 0.28 } else if calm_mood { 0.16 } else { 0.06 };
                let kind = if roll < slow_thresh {
                    BlinkKind::SlowAffectionate
                } else if roll < slow_thresh + 0.18 {
                    BlinkKind::Double
                } else {
                    BlinkKind::Single
                };
                let stag = 0.011 + rand_fn() as f64 * 0.010;
                self.trigger(kind, now, stag);
            }
            self.next_blink_at = now + 2.3 + rand_fn() as f64 * 3.1;
        }

        if !can_blink {
            self.active = false;
            self.second_blink_pending = false;
            self.lid_l.step(0.0, 26.0, 0.85, dt_s);
            self.lid_r.step(0.0, 26.0, 0.85, dt_s);
            self.slow_env += (0.0 - self.slow_env) * (1.0 - (-dt_s * 12.0).exp());
            return;
        }

        if self.active {
            let el_l = (now - self.started_at) as f32;
            let el_r = (now - self.started_at - self.stagger_r) as f32;
            let (tgt_l, om_l, z_l, done_l) = Self::lid_targets(self.kind, el_l);
            let (tgt_r, om_r, z_r, done_r) = Self::lid_targets(self.kind, el_r);
            self.lid_l.step(tgt_l, om_l, z_l, dt_s);
            self.lid_r.step(tgt_r, om_r, z_r, dt_s);
            if done_l && done_r && self.lid_l.val.abs() < 0.015 && self.lid_r.val.abs() < 0.015 {
                self.active = false;
                if !self.second_blink_pending {
                    self.lid_l.snap(0.0);
                    self.lid_r.snap(0.0);
                }
            }
        } else {
            self.lid_l.step(0.0, 24.0, 0.78, dt_s);
            self.lid_r.step(0.0, 24.0, 0.78, dt_s);
            if self.lid_l.val.abs() < 0.006 && self.lid_l.vel.abs() < 0.02 {
                self.lid_l.snap(0.0);
            }
            if self.lid_r.val.abs() < 0.006 && self.lid_r.vel.abs() < 0.02 {
                self.lid_r.snap(0.0);
            }
        }

        let slow_tgt = if self.active && self.kind == BlinkKind::SlowAffectionate {
            ((self.lid_l.val + self.lid_r.val) * 0.5).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.slow_env += (slow_tgt - self.slow_env) * (1.0 - (-dt_s * 10.0).exp());
    }
}

/// Continuously spring-damped live skeletal rig & palette state combining Mochi's velvet-neon look
/// with a real 12-bone Forward-Kinematics cat skeleton (`Root -> SpineLower -> SpineUpper -> Head
/// -> EarL/EarR`, `SpineLower -> Tail0..3`, `SpineUpper -> PawL/PawR`), S-curve spinal springs,
/// soft-body belly jiggle, and Cat Cursor physical blinking.
#[derive(Clone, Copy)]
struct SmoothedRig {
    initialized: bool,
    scale_x: Spring1D,
    scale_y: Spring1D,
    dx: Spring1D,
    dy: Spring1D,
    rot_deg: Spring1D,
    spine_lo_rot: Spring1D,
    spine_hi_rot: Spring1D,
    belly_dx: Spring1D,
    head_dx: Spring1D,
    head_dy: Spring1D,
    head_rot_deg: Spring1D,
    ear_l: Spring1D,
    ear_r: Spring1D,
    tail_ang: [Spring1D; 4],
    tail_dy: f32,
    prev_body_dy_vel: f32,
    rim: [Color32; 5],
    belly: [Color32; 3],
    glow: Color32,
    alpha_blush: f32,
    alpha_disco: f32,
    alpha_karaoke: f32,
    alpha_sonic: f32,
    alpha_headphones: f32,
    alpha_vinyl: f32,
    alpha_paw_l: f32,
    alpha_paw_r: f32,
    alpha_paw_wash: f32,
    alpha_sleep_bubble: f32,
    paw_l: (f32, f32, f32),
    paw_r: (f32, f32, f32),
    paw_wash: (f32, f32),
    sleep_bubble: f32,
    settling: bool,
}

impl Default for SmoothedRig {
    fn default() -> Self {
        let idle = mood_spec(Mood::Idle);
        Self {
            initialized: false,
            scale_x: Spring1D::new(1.0),
            scale_y: Spring1D::new(1.0),
            dx: Spring1D::new(0.0),
            dy: Spring1D::new(0.0),
            rot_deg: Spring1D::new(0.0),
            spine_lo_rot: Spring1D::new(0.0),
            spine_hi_rot: Spring1D::new(0.0),
            belly_dx: Spring1D::new(0.0),
            head_dx: Spring1D::new(0.0),
            head_dy: Spring1D::new(0.0),
            head_rot_deg: Spring1D::new(0.0),
            ear_l: Spring1D::new(0.0),
            ear_r: Spring1D::new(0.0),
            tail_ang: [Spring1D::new(0.0); 4],
            tail_dy: 0.0,
            prev_body_dy_vel: 0.0,
            rim: idle.rim,
            belly: idle.belly,
            glow: idle.glow,
            alpha_blush: 0.0,
            alpha_disco: 0.0,
            alpha_karaoke: 0.0,
            alpha_sonic: 0.0,
            alpha_headphones: 0.0,
            alpha_vinyl: 0.0,
            alpha_paw_l: 0.0,
            alpha_paw_r: 0.0,
            alpha_paw_wash: 0.0,
            alpha_sleep_bubble: 0.0,
            paw_l: (0.0, 0.0, 1.0),
            paw_r: (0.0, 0.0, 1.0),
            paw_wash: (0.0, 0.0),
            sleep_bubble: 0.0,
            settling: false,
        }
    }
}

impl SmoothedRig {
    #[allow(dead_code)]
    fn step(&mut self, target: &RigPose, spec: MoodSpec, dt: f32) {
        self.step_with_gaze(target, spec, dt, 0.0, 0.0, 0.0, 0.0, 0.0);
    }

    #[allow(clippy::too_many_arguments)]
    fn step_with_gaze(
        &mut self,
        target: &RigPose,
        spec: MoodSpec,
        dt: f32,
        look_x: f32,
        look_y: f32,
        ear_flick_l: f32,
        ear_flick_r: f32,
        slow_blink_env: f32,
    ) {
        if !self.initialized {
            self.initialized = true;
            self.scale_x.snap(target.scale_x);
            self.scale_y.snap(target.scale_y);
            self.dx.snap(target.dx);
            self.dy.snap(target.dy);
            self.rot_deg.snap(target.rot_deg);
            self.spine_lo_rot.snap(target.rot_deg * 0.42);
            self.spine_hi_rot.snap(target.rot_deg * 0.48);
            self.belly_dx.snap(0.0);
            self.head_dx.snap(target.head_dx);
            self.head_dy.snap(target.head_dy);
            self.head_rot_deg.snap(target.head_rot_deg);
            self.ear_l.snap(target.ear_l_deg);
            self.ear_r.snap(target.ear_r_deg);
            for i in 0..4 {
                let frac = (i + 1) as f32 / 4.0;
                let wave_gain = 0.45 + 0.90 * frac;
                let a = target.tail_base_deg
                    + target.tail_wave_amp * wave_gain * (target.tail_wave_phase - i as f32 * 0.65).sin()
                    + target.tail_curl_deg * frac;
                self.tail_ang[i].snap(a);
            }
            self.tail_dy = target.tail_dy;
            self.prev_body_dy_vel = 0.0;
            self.rim = spec.rim;
            self.belly = spec.belly;
            self.glow = spec.glow;
            self.alpha_blush = if target.blush { 1.0 } else { 0.0 };
            self.alpha_disco = if target.disco_phase.is_some() { 1.0 } else { 0.0 };
            self.alpha_karaoke = if target.karaoke_phase.is_some() { 1.0 } else { 0.0 };
            self.alpha_sonic = if target.sonic_phase.is_some() { 1.0 } else { 0.0 };
            self.alpha_headphones = if target.headphones { 1.0 } else { 0.0 };
            self.alpha_vinyl = if target.vinyl_deck { 1.0 } else { 0.0 };
            self.alpha_paw_l = if target.paw_l.is_some() { 1.0 } else { 0.0 };
            self.alpha_paw_r = if target.paw_r.is_some() { 1.0 } else { 0.0 };
            self.alpha_paw_wash = if target.paw_wash.is_some() { 1.0 } else { 0.0 };
            self.alpha_sleep_bubble = if target.sleep_bubble.is_some() { 1.0 } else { 0.0 };
            if let Some(p) = target.paw_l { self.paw_l = p; }
            if let Some(p) = target.paw_r { self.paw_r = p; }
            if let Some(p) = target.paw_wash { self.paw_wash = p; }
            if let Some(s) = target.sleep_bubble { self.sleep_bubble = s; }
            self.settling = false;
            return;
        }
        let dt_s = dt.clamp(0.001, 0.05);
        let k_pose = 1.0 - (-dt_s * 15.0).exp();
        let k_paw = 1.0 - (-dt_s * 17.0).exp();
        let k_alpha = 1.0 - (-dt_s * 10.5).exp();
        let k_col = 1.0 - (-dt_s * 8.0).exp();

        // 1. Root & Pelvis soft-body springs (weight, squish & subtle rebound like Cat Cursor).
        self.scale_x.step(target.scale_x, 20.0, 0.64, dt_s);
        self.scale_y.step(target.scale_y, 20.0, 0.64, dt_s);
        self.dx.step(target.dx, 20.0, 0.68, dt_s);
        self.dy.step(target.dy, 21.0, 0.62, dt_s);
        self.rot_deg.step(target.rot_deg, 19.0, 0.62, dt_s);

        let body_ay = ((self.dy.vel - self.prev_body_dy_vel) / dt_s).clamp(-1200.0, 1200.0);
        self.prev_body_dy_vel = self.dy.vel;

        // 1b. Articulated 2-stage Spine S-curve springs (`SpineLower` -> `SpineUpper`) + soft belly jiggle!
        let spine_lo_tgt = (target.rot_deg * 0.42 + look_x * 1.4).clamp(-12.0, 12.0);
        self.spine_lo_rot.step(spine_lo_tgt, 20.5, 0.60, dt_s);
        let spine_hi_tgt = (target.rot_deg * 0.50 + look_x * 2.2 - self.spine_lo_rot.vel * 0.018).clamp(-14.0, 14.0);
        self.spine_hi_rot.step(spine_hi_tgt, 17.5, 0.54, dt_s);
        let belly_tgt = (-self.rot_deg.vel * 0.036 + target.dx * 0.18 + look_x * 1.8).clamp(-8.0, 8.0);
        self.belly_dx.step(belly_tgt, 15.5, 0.46, dt_s);

        // 2. Coupled Head bone spring riding on `SpineUpper` (lags chest flex, tracks cursor, nods on slow blink).
        let gaze_lean_x = look_x * 4.8;
        let gaze_lean_y = look_y * 3.4 + slow_blink_env * 1.8;
        let head_tgt_dx = (target.head_dx + gaze_lean_x).clamp(-13.0, 13.0);
        let head_tgt_dy = (target.head_dy + gaze_lean_y - self.dy.vel * 0.024).clamp(-12.0, 12.0);
        let head_tgt_rot = (target.head_rot_deg + look_x * 3.6 - self.spine_hi_rot.vel * 0.022).clamp(-16.0, 16.0);
        self.head_dx.step(head_tgt_dx, 16.0, 0.54, dt_s);
        self.head_dy.step(head_tgt_dy, 16.0, 0.54, dt_s);
        self.head_rot_deg.step(head_tgt_rot, 15.5, 0.52, dt_s);

        // 3. Independent articulated Left & Right Ear bone springs with inertial follow-through!
        let ear_inert_y = (-body_ay * 0.013).clamp(-12.0, 12.0);
        let ear_inert_r = (-self.spine_hi_rot.vel * 0.030 - self.head_rot_deg.vel * 0.032).clamp(-11.0, 11.0);
        let slow_ear_dip = slow_blink_env * 4.2;
        let ear_l_tgt = (target.ear_l_deg + ear_flick_l - slow_ear_dip - ear_inert_y + ear_inert_r).clamp(-32.0, 24.0);
        let ear_r_tgt = (target.ear_r_deg + ear_flick_r + slow_ear_dip + ear_inert_y + ear_inert_r).clamp(-24.0, 32.0);
        self.ear_l.step(ear_l_tgt, 27.5, 0.35, dt_s);
        self.ear_r.step(ear_r_tgt, 27.5, 0.35, dt_s);
        self.ear_l.val = self.ear_l.val.clamp(-34.0, 26.0);
        self.ear_r.val = self.ear_r.val.clamp(-26.0, 34.0);

        // 4. 4-bone (`Tail0..Tail3`) sitting Cat Cursor traveling-wave tail chain rooted on `SpineLower`!
        const TAIL_OMEGAS: [f32; 4] = [21.0, 19.0, 17.0, 15.0];
        for i in 0..4 {
            let frac = (i + 1) as f32 / 4.0;
            let wave_gain = 0.45 + 0.90 * frac;
            let wave = target.tail_wave_amp * wave_gain * (target.tail_wave_phase - i as f32 * 0.65).sin();
            let whip = (-self.dy.vel * 0.044 * frac - self.spine_lo_rot.vel * 0.048 * frac).clamp(-26.0, 26.0);
            let tgt_a = (target.tail_base_deg + wave + target.tail_curl_deg * frac + whip).clamp(-56.0, 68.0);
            self.tail_ang[i].step(tgt_a, TAIL_OMEGAS[i], 0.44, dt_s);
        }
        self.tail_dy += (target.tail_dy - self.tail_dy) * k_pose;

        let mut max_alpha_err = 0.0f32;
        let mut damp_alpha = |cur: &mut f32, tgt: f32, k: f32| {
            max_alpha_err = max_alpha_err.max((tgt - *cur).abs());
            *cur += (tgt - *cur) * k;
        };

        damp_alpha(&mut self.alpha_blush, if target.blush { 1.0 } else { 0.0 }, k_alpha);
        damp_alpha(&mut self.alpha_disco, if target.disco_phase.is_some() { 1.0 } else { 0.0 }, k_alpha);
        damp_alpha(&mut self.alpha_karaoke, if target.karaoke_phase.is_some() { 1.0 } else { 0.0 }, k_alpha);
        damp_alpha(&mut self.alpha_sonic, if target.sonic_phase.is_some() { 1.0 } else { 0.0 }, k_alpha);
        damp_alpha(&mut self.alpha_headphones, if target.headphones { 1.0 } else { 0.0 }, k_alpha);
        damp_alpha(&mut self.alpha_vinyl, if target.vinyl_deck { 1.0 } else { 0.0 }, k_alpha);
        damp_alpha(&mut self.alpha_paw_l, if target.paw_l.is_some() { 1.0 } else { 0.0 }, k_alpha);
        damp_alpha(&mut self.alpha_paw_r, if target.paw_r.is_some() { 1.0 } else { 0.0 }, k_alpha);
        damp_alpha(&mut self.alpha_paw_wash, if target.paw_wash.is_some() { 1.0 } else { 0.0 }, k_alpha);
        damp_alpha(&mut self.alpha_sleep_bubble, if target.sleep_bubble.is_some() { 1.0 } else { 0.0 }, k_alpha);

        if let Some((tx, ty, tsy)) = target.paw_l {
            if self.alpha_paw_l < 0.04 {
                self.paw_l = (tx, ty + 6.0, tsy);
            } else {
                self.paw_l.0 += (tx - self.paw_l.0) * k_paw;
                self.paw_l.1 += (ty - self.paw_l.1) * k_paw;
                self.paw_l.2 += (tsy - self.paw_l.2) * k_paw;
            }
        }
        if let Some((tx, ty, tsy)) = target.paw_r {
            if self.alpha_paw_r < 0.04 {
                self.paw_r = (tx, ty + 6.0, tsy);
            } else {
                self.paw_r.0 += (tx - self.paw_r.0) * k_paw;
                self.paw_r.1 += (ty - self.paw_r.1) * k_paw;
                self.paw_r.2 += (tsy - self.paw_r.2) * k_paw;
            }
        }
        if let Some((tx, ty)) = target.paw_wash {
            if self.alpha_paw_wash < 0.04 {
                self.paw_wash = (tx, ty);
            } else {
                self.paw_wash.0 += (tx - self.paw_wash.0) * k_paw;
                self.paw_wash.1 += (ty - self.paw_wash.1) * k_paw;
            }
        }
        if let Some(sb) = target.sleep_bubble {
            self.sleep_bubble += (sb - self.sleep_bubble) * k_pose;
        }

        let mut col_delta = 0i32;
        for i in 0..5 {
            col_delta = col_delta
                .max((self.rim[i].r() as i32 - spec.rim[i].r() as i32).abs())
                .max((self.rim[i].g() as i32 - spec.rim[i].g() as i32).abs())
                .max((self.rim[i].b() as i32 - spec.rim[i].b() as i32).abs());
            self.rim[i] = theme::lerp_color(self.rim[i], spec.rim[i], k_col);
        }
        for i in 0..3 {
            self.belly[i] = theme::lerp_color(self.belly[i], spec.belly[i], k_col);
        }
        self.glow = theme::lerp_color(self.glow, spec.glow, k_col);

        let spring_energy = self.ear_l.vel.abs()
            + self.ear_r.vel.abs()
            + self.head_dx.vel.abs()
            + self.spine_hi_rot.vel.abs()
            + self.belly_dx.vel.abs();
        self.settling = max_alpha_err > 0.025 || col_delta > 3 || spring_energy > 4.5;
    }
}

pub struct MascotState {
    pub mood: Mood,
    pub active_action: Option<(CuteAction, f64)>, // (action, started_at)
    pub auto_idle: bool,
    pub speech_mode: SpeechMode,
    pub eye_color: EyeColor,
    pub fur_skin: FurSkin,
    pub show_bones: bool,

    // Timed mood boosts from user actions
    love_until: f64,
    dj_until: f64,
    spatial_boost_until: f64,
    prev_spatial_or_ai: bool,

    // Idle & sleep tracking
    paused_since: Option<f64>,
    sleep_snoozed_until: f64,
    was_playing: bool,
    last_track_hash: u64,
    skip_times: Vec<f64>,

    // Cached semantic + cloud-intel track context (0 frame cost on steady frames)
    ctx_track_hash: u64,
    ctx_lyrics_lines: usize,
    ctx_intel_applied: bool,
    track_vibe: SongVibe,
    track_vibe_score: f32,
    track_disco_affinity: bool,
    pub track_is_rainy: bool,
    pub track_instrument: TrackInstrument,
    track_official_bpm: f32,
    intel_cache: Arc<Mutex<HashMap<u64, TrackIntel>>>,
    intel_inflight: HashSet<u64>,
    intel_disk_loaded: bool,
    prev_track_vibe: Option<SongVibe>,
    track_title_short: String,
    track_artist_short: String,
    track_liked: bool,
    track_play_counts: HashMap<u64, u32>,
    track_started_at: f64,
    track_intro_announced: bool,
    track_drop_announced: bool,

    // Auto-idle, music-context triggers, multi-click combo & physical Cat Cursor blink engine
    next_idle_action_at: f64,
    next_music_action_at: f64,
    idle_action_bag: Vec<usize>,
    click_streak: u8,
    last_click_at: f64,
    blink: BlinkPhysics,
    next_particle_at: f64,

    // 3-band smoothed audio energy, kick flux, BPM regularity & danceability
    smooth_bass: f32,
    smooth_mid: f32,
    smooth_high: f32,
    smooth_energy: f32,
    smooth_flux: f32,
    song_baseline: f32,
    music_phase: MusicPhase,
    phase_changed_at: f64,
    phase_candidate: Option<(MusicPhase, f64)>,
    party_style: PartyStyle,
    climax_reroll_at: f64,
    prev_bass: f32,
    last_beat_at: f64,
    beat_sec: f32, // ~0.5s (120 BPM) default, adapts in [0.32, 0.95]
    smooth_beat_sec: f32,
    beat_phase: f64, // monotonic integrated phase (beats) — zero teleport when BPM adapts!
    beat_intervals: [f32; 8],
    beat_count: usize,
    beat_confidence: f32,
    danceability: f32,

    // Smooth interpolated rig & palette (2nd-order Cat Cursor physics)
    rig: SmoothedRig,
    song_eye_color: Color32,
    last_dt: f32,

    // Autonomous subtle cat ear radar flicks & idle micro-saccades
    ear_flick_l: f32,
    ear_flick_r: f32,
    ear_flick_until: f64,
    next_ear_flick_at: f64,
    saccade_x: f32,
    saccade_y: f32,
    next_saccade_at: f64,

    // Lyrics + Spatial simultaneous randomizer
    combo_active: bool,
    combo_pick_lyrics: bool,
    combo_switch_at: f64,

    // Smoothed cursor tracking (-1..1)
    look_x: f32,
    look_y: f32,
    near_hover_secs: f32,
    last_pounce_at: f64,

    // Breakpoint-only, zero-repeat speech bubble engine + Cat Cursor spring pop-in
    was_hovered: bool,
    speech_text: String,
    speech_until: f64,
    bubble_spring: Spring1D,
    last_breakpoint_speech_at: f64,
    greeted_startup: bool,
    announced_late_night: bool,
    listen_secs_total: f64,
    last_milestone_mins: u32,
    shuffle_bags: HashMap<&'static str, Vec<usize>>,
    recent_speech_hashes: VecDeque<u64>,

    // Cached macOS system volume/mute
    sys_vol: f32,
    sys_muted: bool,
    sys_vol_checked_at: f64,

    // Deterministic lightweight PRNG & particles
    rng: u64,
    particles: Vec<Particle>,
    last_now: f64,
}

impl Default for MascotState {
    fn default() -> Self {
        Self {
            mood: Mood::Idle,
            active_action: None,
            auto_idle: true,
            speech_mode: SpeechMode::Smart,
            eye_color: EyeColor::Gold,
            fur_skin: FurSkin::Black,
            show_bones: false,
            love_until: 0.0,
            dj_until: 0.0,
            spatial_boost_until: 0.0,
            prev_spatial_or_ai: false,
            paused_since: None,
            sleep_snoozed_until: 0.0,
            was_playing: false,
            last_track_hash: 0,
            skip_times: Vec::with_capacity(8),
            ctx_track_hash: 0,
            ctx_lyrics_lines: usize::MAX,
            ctx_intel_applied: false,
            track_vibe: SongVibe::ChillGroove,
            track_vibe_score: 0.0,
            track_disco_affinity: false,
            track_is_rainy: false,
            track_instrument: TrackInstrument::None,
            track_official_bpm: 0.0,
            intel_cache: Arc::new(Mutex::new(HashMap::new())),
            intel_inflight: HashSet::new(),
            intel_disk_loaded: false,
            prev_track_vibe: None,
            track_title_short: String::new(),
            track_artist_short: String::new(),
            track_liked: false,
            track_play_counts: HashMap::new(),
            track_started_at: 0.0,
            track_intro_announced: false,
            track_drop_announced: false,
            next_idle_action_at: 0.0,
            next_music_action_at: 0.0,
            idle_action_bag: Vec::new(),
            click_streak: 0,
            last_click_at: -10.0,
            blink: BlinkPhysics::default(),
            next_particle_at: 0.0,
            smooth_bass: 0.0,
            smooth_mid: 0.0,
            smooth_high: 0.0,
            smooth_energy: 0.0,
            smooth_flux: 0.0,
            song_baseline: 0.24,
            music_phase: MusicPhase::Normal,
            phase_changed_at: 0.0,
            phase_candidate: None,
            party_style: PartyStyle::Edm,
            climax_reroll_at: 0.0,
            prev_bass: 0.0,
            last_beat_at: 0.0,
            beat_sec: 0.5,
            smooth_beat_sec: 0.5,
            beat_phase: 0.0,
            beat_intervals: [0.5; 8],
            beat_count: 0,
            beat_confidence: 0.0,
            danceability: 0.35,
            rig: SmoothedRig::default(),
            song_eye_color: hex(0xFFD046),
            last_dt: 1.0 / 60.0,
            ear_flick_l: 0.0,
            ear_flick_r: 0.0,
            ear_flick_until: 0.0,
            next_ear_flick_at: 0.0,
            saccade_x: 0.0,
            saccade_y: 0.0,
            next_saccade_at: 0.0,
            combo_active: false,
            combo_pick_lyrics: true,
            combo_switch_at: 0.0,
            look_x: 0.0,
            look_y: 0.0,
            near_hover_secs: 0.0,
            last_pounce_at: -20.0,
            was_hovered: false,
            speech_text: String::new(),
            speech_until: 0.0,
            bubble_spring: Spring1D::new(0.0),
            last_breakpoint_speech_at: -120.0,
            greeted_startup: false,
            announced_late_night: false,
            listen_secs_total: 0.0,
            last_milestone_mins: 0,
            shuffle_bags: HashMap::new(),
            recent_speech_hashes: VecDeque::with_capacity(28),
            sys_vol: 0.5,
            sys_muted: false,
            sys_vol_checked_at: -10.0,
            rng: 0x5EED_CAFE_1337_A11Eu64,
            particles: Vec::with_capacity(16),
            last_now: 0.0,
        }
    }
}

impl MascotState {
    #[allow(dead_code)]
    pub fn new(auto_idle: bool) -> Self {
        Self { auto_idle, ..Self::default() }
    }

    #[allow(dead_code)]
    pub fn new_with_eye(auto_idle: bool, eye_color: EyeColor) -> Self {
        Self { auto_idle, eye_color, ..Self::default() }
    }

    pub fn new_with_appearance(auto_idle: bool, eye_color: EyeColor, fur_skin: FurSkin) -> Self {
        Self { auto_idle, eye_color, fur_skin, ..Self::default() }
    }

    fn next_rand(&mut self) -> f32 {
        // xorshift64*
        let mut x = self.rng;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng = x;
        let v = x.wrapping_mul(0x2545_F491_4F6C_DD1D);
        ((v >> 40) as u32) as f32 / ((1u32 << 24) as f32)
    }

    fn pick<'a>(&mut self, items: &'a [&'a str]) -> &'a str {
        let idx = (self.next_rand() * items.len() as f32) as usize;
        items[idx.min(items.len().saturating_sub(1))]
    }

    /// Zero-repeat Shuffle-Bag picker with 24-line global LRU history.
    /// Never repeats any line in a bank until every line in that bank has been spoken.
    fn pick_unique(&mut self, bank_key: &'static str, items: &[&str]) -> String {
        if items.is_empty() {
            return String::new();
        }
        let n = items.len();
        let mut bag = self.shuffle_bags.remove(bank_key).unwrap_or_default();
        if bag.is_empty() || bag.iter().any(|&idx| idx >= n) {
            bag = (0..n).collect();
            // Fisher-Yates shuffle
            for i in (1..n).rev() {
                let j = ((self.next_rand() * (i + 1) as f32) as usize).min(i);
                bag.swap(i, j);
            }
        }
        // Prefer an entry not in the global recent 24-line ring.
        let pick_pos = bag
            .iter()
            .position(|&idx| !self.recent_speech_hashes.contains(&fnv1a_str(items[idx])))
            .unwrap_or(0);
        let chosen_idx = bag.remove(pick_pos);
        self.shuffle_bags.insert(bank_key, bag);
        let chosen = items[chosen_idx].to_owned();
        self.record_spoken(&chosen);
        chosen
    }

    fn record_spoken(&mut self, text: &str) {
        let h = fnv1a_str(text);
        if self.recent_speech_hashes.len() >= 24 {
            self.recent_speech_hashes.pop_front();
        }
        self.recent_speech_hashes.push_back(h);
    }

    fn mood_bank_key(m: Mood) -> &'static str {
        match m {
            Mood::Idle => "m-idle",
            Mood::Chill => "m-chill",
            Mood::Edm => "m-edm",
            Mood::Sad => "m-sad",
            Mood::Love => "m-love",
            Mood::Sleep => "m-sleep",
            Mood::Loading => "m-loading",
            Mood::Offline => "m-offline",
            Mood::Lyrics => "m-lyrics",
            Mood::Spatial => "m-spatial",
            Mood::Dj => "m-dj",
            Mood::Disco => "m-disco",
            Mood::MaxVol => "m-maxvol",
            Mood::Shazam => "m-shazam",
            Mood::DeepSleep => "m-deepsleep",
        }
    }

    fn action_bank_key(a: CuteAction) -> &'static str {
        match a {
            CuteAction::Pet => "a-pet",
            CuteAction::Knead => "a-knead",
            CuteAction::Wash => "a-wash",
            CuteAction::Stretch => "a-stretch",
            CuteAction::EarTwitch => "a-ear",
            CuteAction::Grumpy => "a-grumpy",
            CuteAction::Pounce => "a-pounce",
            CuteAction::Starstruck => "a-star",
            CuteAction::LeftPaw => "a-lpaw",
            CuteAction::RightPaw => "a-rpaw",
            CuteAction::BothPaws => "a-bpaws",
            CuteAction::SparkleEyes => "a-sparkle-eyes",
            CuteAction::Lightstick => "a-lightstick",
            CuteAction::PushCup => "a-pushcup",
            CuteAction::PuffUp => "a-puffup",
            CuteAction::HeartEyes => "a-hearteyes",
            CuteAction::CardboardBox => "a-box",
            CuteAction::YarnBall => "a-yarn",
            CuteAction::ToiletPaper => "a-tp",
            CuteAction::WaterfallCry => "a-wfcry",
            CuteAction::EatPizza => "a-pizza",
            CuteAction::ChristmasTree => "a-xmas",
            CuteAction::CozyScarf => "a-scarf",
            CuteAction::HoldKnife => "a-knife",
            CuteAction::RainUmbrella => "a-rain",
            CuteAction::Confused => "a-confused",
            CuteAction::LowBattery => "a-lowbat",
            CuteAction::SoulBurn => "a-soulburn",
            CuteAction::SickBlanket => "a-sick",
            CuteAction::BubbleBath => "a-bath",
            CuteAction::ToiletTime => "a-toilet",
            CuteAction::Fishbowl => "a-fishbowl",
            CuteAction::PlayGuitar => "a-guitar",
            CuteAction::PlayPiano => "a-piano",
            CuteAction::PlayDrums => "a-drums",
            CuteAction::PlayTrumpet => "a-trumpet",
        }
    }

    /// Build a contextual line for the active mood/action, weaving in live artist/title when natural.
    fn compose_contextual_line(&mut self, mood: Mood, action: Option<CuteAction>) -> String {
        if let Some(act) = action {
            return self.pick_unique(Self::action_bank_key(act), action_speech_lines(act));
        }
        // ~35% of the time when a track artist is known, weave the artist name naturally into the line!
        if !self.track_artist_short.is_empty() && self.next_rand() < 0.35 {
            let artist = self.track_artist_short.clone();
            let tmpl = match mood {
                Mood::Sad => Some(self.pick_unique(
                    "ctx-sad-artist",
                    &[
                        "Nhạc của {a} nghe thấm thật sự...",
                        "Đoạn này của {a} sâu lắng quá...",
                        "Nghe {a} lúc yên tĩnh hợp ghê ♥",
                        "Giọng {a} làm lòng dịu lại hẳn...",
                    ],
                )),
                Mood::Chill => Some(self.pick_unique(
                    "ctx-chill-artist",
                    &[
                        "Nhạc {a} nghe lúc nào cũng êm ✦",
                        "Vibe của {a} cuốn nhẹ quá nè~",
                        "Bật {a} lên là thấy thư giãn liền ♫",
                        "Gu {a} nghe hoài không chán luôn~",
                    ],
                )),
                Mood::Edm | Mood::Dj | Mood::Disco => Some(self.pick_unique(
                    "ctx-party-artist",
                    &[
                        "{a} lên beat cháy quá trời!!",
                        "Nhịp của {a} nghe cuốn không ngồi yên nổi ✦",
                        "Đoạn này của {a} cực đã tai!! ♪",
                        "Lên sàn cùng {a} luôn nào ♫",
                    ],
                )),
                Mood::Love => Some(self.pick_unique(
                    "ctx-love-artist",
                    &[
                        "Thả tim liền cho {a} luôn ♥",
                        "Bài của {a} đúng tủ rồi đó ✦",
                        "Cất ngay bài này của {a} nha ♥",
                    ],
                )),
                _ => None,
            };
            if let Some(t) = tmpl {
                let rendered = t.replace("{a}", &artist);
                self.record_spoken(&rendered);
                return rendered;
            }
        }
        self.pick_unique(Self::mood_bank_key(mood), mood_speech_lines(mood))
    }

    /// Speak at a Breakpoint (respects `speech_mode` and 55s ambient cooldown unless `urgent` user interaction).
    fn speak_breakpoint(&mut self, text: String, now: f64, duration_secs: f64, urgent: bool) {
        if self.speech_mode == SpeechMode::Off {
            return;
        }
        if self.speech_mode == SpeechMode::TouchOnly && !urgent {
            return;
        }
        if !urgent && now - self.last_breakpoint_speech_at < 55.0 {
            return;
        }
        if !text.is_empty() {
            self.speech_text = text;
            self.speech_until = now + duration_secs;
            if !urgent {
                self.last_breakpoint_speech_at = now;
            }
        }
    }

    /// Fast pre-check so callers avoid borrowing/cloning track metadata on steady frames.
    pub fn needs_track_context(&self, track_hash: u64, lyrics_lines: usize) -> bool {
        if track_hash == 0 {
            self.ctx_track_hash != 0
        } else {
            let intel_ready = !self.ctx_intel_applied
                && self.intel_cache.lock().is_ok_and(|m| m.contains_key(&track_hash));
            track_hash != self.ctx_track_hash || lyrics_lines != self.ctx_lyrics_lines || intel_ready
        }
    }

    pub fn set_track_liked(&mut self, liked: bool) {
        self.track_liked = liked;
    }

    /// Spawn a one-shot background iTunes (Apple Music Genre) + Deezer (Studio BPM & Gain) lookup
    /// for `track_hash` if not already cached on disk or in flight.
    pub fn ensure_cloud_intel(&mut self, backend: &crate::backend::Backend, track_hash: u64, title: &str, artist: &str) {
        if track_hash == 0 || title.trim().is_empty() {
            return;
        }
        let disk_path: PathBuf = backend.data_dir().join("mascot-intel.json");
        if !self.intel_disk_loaded {
            self.intel_disk_loaded = true;
            let loaded = load_intel_disk(&disk_path);
            if let Ok(mut guard) = self.intel_cache.lock() {
                guard.extend(loaded);
            }
        }
        if self.intel_cache.lock().is_ok_and(|m| m.contains_key(&track_hash)) {
            return;
        }
        if !self.intel_inflight.insert(track_hash) {
            return;
        }
        let clean_t = clean_search_term(title);
        let clean_a = clean_search_term(artist);
        let query = if clean_a.is_empty() { clean_t } else { format!("{clean_a} {clean_t}") };
        if query.trim().is_empty() {
            return;
        }
        let http = backend.http();
        let cache = Arc::clone(&self.intel_cache);
        let wake_backend = backend.clone();
        backend.spawn(async move {
            let (genre_opt, dz_opt) = tokio::join!(
                fetch_itunes_genre(&http, &query),
                fetch_deezer_bpm_gain(&http, &query),
            );
            let intel = TrackIntel {
                genre: genre_opt.unwrap_or_default(),
                bpm: dz_opt.map_or(0.0, |(b, _)| b),
                gain: dz_opt.map_or(-9.0, |(_, g)| g),
            };
            if let Ok(mut guard) = cache.lock() {
                guard.insert(track_hash, intel);
                save_intel_disk(&disk_path, &guard);
            }
            wake_backend.wake();
        });
    }

    /// Sync semantic metadata + loaded lyrics + cloud genre/BPM intel for the currently playing track.
    /// Cached by `(track_hash, lyrics_line_count, intel_applied)` so steady frames exit immediately in ~2ns.
    #[allow(clippy::too_many_arguments)]
    pub fn sync_track_context(
        &mut self,
        track_hash: u64,
        title: &str,
        artist: &str,
        album: &str,
        lyrics: Option<&crate::lyrics::Lyrics>,
        liked: bool,
        now: f64,
    ) {
        let lyrics_lines = lyrics.map_or(0, |l| l.lines.len());
        self.track_liked = liked;
        if track_hash == 0 {
            if self.ctx_track_hash != 0 {
                self.ctx_track_hash = 0;
                self.ctx_lyrics_lines = usize::MAX;
                self.ctx_intel_applied = false;
                self.track_title_short.clear();
                self.track_artist_short.clear();
                self.track_vibe = SongVibe::ChillGroove;
                self.track_vibe_score = 0.0;
                self.track_disco_affinity = false;
                self.track_is_rainy = false;
                self.track_instrument = TrackInstrument::None;
                self.track_official_bpm = 0.0;
            }
            return;
        }
        let cached_intel = self.intel_cache.lock().ok().and_then(|m| m.get(&track_hash).cloned());
        let is_new_track = track_hash != self.ctx_track_hash;
        let intel_newly_ready = cached_intel.is_some() && !self.ctx_intel_applied;
        if !is_new_track && lyrics_lines == self.ctx_lyrics_lines && !intel_newly_ready {
            return;
        }
        if is_new_track {
            if self.ctx_track_hash != 0 {
                self.prev_track_vibe = Some(self.track_vibe);
            }
            self.ctx_track_hash = track_hash;
            self.ctx_intel_applied = false;
            self.track_title_short = shorten_display(title, 22);
            self.track_artist_short = shorten_display(artist, 18);
            *self.track_play_counts.entry(track_hash).or_insert(0) += 1;
            self.track_started_at = now;
            self.track_intro_announced = false;
            self.track_drop_announced = false;
        }
        self.ctx_lyrics_lines = lyrics_lines;
        if cached_intel.is_some() {
            self.ctx_intel_applied = true;
        }
        let (vibe, score, disco, preferred) = analyze_song_vibe(title, artist, album, lyrics, cached_intel.as_ref());
        self.track_vibe = vibe;
        self.track_vibe_score = score;
        self.track_disco_affinity = disco;
        self.track_is_rainy = detect_rain_track(title, album, lyrics);
        self.track_instrument = detect_track_instrument(title, artist, album, cached_intel.as_ref());
        self.party_style = if self.track_instrument == TrackInstrument::Dj {
            PartyStyle::Dj
        } else {
            preferred
        };
        if let Some(ti) = cached_intel
            && ti.bpm > 55.0
            && ti.bpm < 200.0
        {
            self.track_official_bpm = ti.bpm;
            self.beat_sec = (60.0 / ti.bpm).clamp(0.32, 0.95);
        } else if is_new_track {
            self.track_official_bpm = 0.0;
        }
    }

    fn pick_party_style(&mut self, avoid_same: bool) -> PartyStyle {
        if self.track_disco_affinity && self.next_rand() < 0.68 {
            return PartyStyle::Disco;
        }
        const ALL: [PartyStyle; 3] = [PartyStyle::Edm, PartyStyle::Dj, PartyStyle::Disco];
        let mut chosen = ALL[(self.next_rand() * 3.0) as usize % 3];
        if avoid_same && chosen == self.party_style {
            chosen = ALL[((self.next_rand() * 2.0) as usize + 1 + match self.party_style {
                PartyStyle::Edm => 0,
                PartyStyle::Dj => 1,
                PartyStyle::Disco => 2,
            }) % 3];
        }
        chosen
    }

    /// Trigger an exclusive cute action (strict Single-Motion: cancels previous action and pauses base mood).
    pub fn trigger_action(&mut self, action: CuteAction, now: f64, show_speech_bubble: bool) {
        self.active_action = Some((action, now));
        let line = self.pick_unique(Self::action_bank_key(action), action_speech_lines(action));
        if show_speech_bubble {
            self.speak_breakpoint(line, now, (action_duration(action) + 0.9).clamp(2.4, 3.6), true);
        } else {
            self.speech_text = line;
        }
        // Action-specific burst particles (unified random big/small sizes, crisp-then-fade drift).
        match action {
            CuteAction::Pet => {
                // Playful "MEOW!" callout + strictly 2–3 randomized big/small floating hearts.
                let meow_x = 0.34 + self.next_rand() * 0.32;
                let meow_y = 0.14 + self.next_rand() * 0.12;
                self.spawn_particle("MEOW!", hex(0xFFF2FA), now, 1.85, meow_x, meow_y, 11.2, false);

                let heart_count = if self.next_rand() < 0.5 { 2 } else { 3 };
                let heart_cols = [hex(0xF396D8), hex(0xFFB7E4), hex(0xC49BFF)];
                for i in 0..heart_count {
                    let sym = if i == 1 && self.next_rand() < 0.45 { "♡" } else { "♥" };
                    let col = heart_cols[(i + (self.next_rand() * 3.0) as usize) % heart_cols.len()];
                    let x = 0.18 + self.next_rand() * 0.64;
                    let y = 0.16 + self.next_rand() * 0.22;
                    let delay = 0.06 + i as f64 * (0.12 + self.next_rand() as f64 * 0.08);
                    self.spawn_particle(sym, col, now + delay, 1.95, x, y, 12.2, false);
                }
            }
            CuteAction::Knead => {
                for i in 0..2 {
                    let x = 0.30 + self.next_rand() * 0.40;
                    self.spawn_particle("prrr~", hex(0xFFB7E4), now + i as f64 * 0.95, 1.9, x, 0.22, 10.5, false);
                }
            }
            CuteAction::Wash => {
                for i in 0..3 {
                    let col = if i % 2 == 0 { hex(0xF4ECFF) } else { hex(0x94B8FF) };
                    let x = 0.26 + self.next_rand() * 0.48;
                    self.spawn_particle("✦", col, now + i as f64 * 0.65, 1.8, x, 0.22, 11.5, false);
                }
            }
            CuteAction::Starstruck => {
                for (i, &sym) in ["✦", "♥", "✦"].iter().enumerate() {
                    let col = if i % 2 == 0 { hex(0xFFA6D6) } else { hex(0xB98BFF) };
                    let x = 0.22 + self.next_rand() * 0.56;
                    self.spawn_particle(sym, col, now + i as f64 * 0.20, 1.9, x, 0.20, 12.2, false);
                }
            }
            CuteAction::SparkleEyes => {
                let count = if self.next_rand() < 0.5 { 2 } else { 3 };
                for i in 0..count {
                    let sym = if i == 1 { "♥" } else { "✦" };
                    let col = if sym == "♥" { hex(0xFFB7E4) } else { hex(0xFFE07A) };
                    let x = 0.18 + self.next_rand() * 0.64;
                    let delay = 0.10 + i as f64 * 0.22;
                    self.spawn_particle(sym, col, now + delay, 2.0, x, 0.18, 12.4, false);
                }
            }
            CuteAction::HeartEyes => {
                let count = if self.next_rand() < 0.5 { 2 } else { 3 };
                let cols = [hex(0xFF4D6D), hex(0xF396D8), hex(0xFF758F)];
                for i in 0..count {
                    let x = 0.16 + self.next_rand() * 0.68;
                    let delay = 0.08 + i as f64 * 0.20;
                    self.spawn_particle("♥", cols[i % cols.len()], now + delay, 2.0, x, 0.18, 12.8, false);
                }
            }
            CuteAction::Lightstick => {
                for (i, &sym) in ["✦", "♪", "♫"].iter().enumerate() {
                    let col = if i % 2 == 0 { hex(0xFF85C8) } else { hex(0xFFFFFF) };
                    let x = 0.18 + self.next_rand() * 0.64;
                    self.spawn_particle(sym, col, now + i as f64 * 0.26, 1.85, x, 0.14, 12.0, false);
                }
            }
            CuteAction::EatPizza => {
                for i in 0..3 {
                    let col = if i % 2 == 0 { hex(0xFFD046) } else { hex(0xFFB7E4) };
                    let x = 0.26 + self.next_rand() * 0.48;
                    self.spawn_particle("✦", col, now + 0.35 + i as f64 * 0.55, 1.7, x, 0.20, 10.8, false);
                }
            }
            CuteAction::ChristmasTree => {
                for i in 0..3 {
                    let col = [hex(0xFFE580), hex(0xFF8A7A), hex(0xC8F568)][i % 3];
                    let x = 0.16 + self.next_rand() * 0.68;
                    self.spawn_particle("✦", col, now + 0.15 + i as f64 * 0.45, 1.9, x, 0.16, 11.8, false);
                }
            }
            CuteAction::BubbleBath => {
                for i in 0..3 {
                    let x = 0.18 + self.next_rand() * 0.64;
                    self.spawn_particle("○", hex(0xD6F2FF), now + 0.20 + i as f64 * 0.48, 2.0, x, 0.22, 11.2, false);
                }
            }
            CuteAction::SoulBurn => {
                for i in 0..2 {
                    let col = if i == 0 { hex(0xFF7B2E) } else { hex(0xFFD046) };
                    let x = 0.24 + self.next_rand() * 0.52;
                    self.spawn_particle("✦", col, now + 0.25 + i as f64 * 0.50, 1.6, x, 0.14, 11.4, false);
                }
            }
            CuteAction::PlayGuitar => {
                for (i, &sym) in ["♪", "⚡", "♫"].iter().enumerate() {
                    let col = if i == 1 { hex(0xFFD046) } else { Color32::WHITE };
                    let x = 0.14 + self.next_rand() * 0.72;
                    self.spawn_particle(sym, col, now + 0.15 + i as f64 * 0.45, 1.85, x, 0.16, 12.2, false);
                }
            }
            CuteAction::PlayPiano => {
                for (i, &sym) in ["♪", "♫", "✦"].iter().enumerate() {
                    let col = if i % 2 == 0 { hex(0xFFB7E4) } else { hex(0x94B8FF) };
                    let x = 0.18 + self.next_rand() * 0.64;
                    self.spawn_particle(sym, col, now + 0.20 + i as f64 * 0.52, 1.95, x, 0.18, 11.8, false);
                }
            }
            CuteAction::PlayDrums => {
                for (i, &sym) in ["✦", "♪", "♫"].iter().enumerate() {
                    let col = if i == 0 { hex(0xFFE07A) } else { hex(0x94B8FF) };
                    let x = 0.16 + self.next_rand() * 0.68;
                    self.spawn_particle(sym, col, now + 0.12 + i as f64 * 0.42, 1.75, x, 0.14, 12.4, false);
                }
            }
            CuteAction::PlayTrumpet => {
                for (i, &sym) in ["♫", "♪", "✦"].iter().enumerate() {
                    let col = if i % 2 == 0 { hex(0xFFD046) } else { hex(0xFFF2D6) };
                    let x = 0.55 + self.next_rand() * 0.35;
                    self.spawn_particle(sym, col, now + 0.15 + i as f64 * 0.45, 1.90, x, 0.20, 12.2, false);
                }
            }
            _ => {}
        }
    }

    /// Multi-click interaction combo on Mochi:
    /// - 1st click: Vuốt ve (`CuteAction::Pet`)
    /// - 2nd click: Cute (`CuteAction::SparkleEyes`)
    /// - 3rd click: Dễ thương (`CuteAction::HeartEyes`)
    /// - 4th+ click: Xù lông (`CuteAction::PuffUp`)
    pub fn on_click(&mut self, now: f64) -> CuteAction {
        self.wake(now, false);
        if self.last_click_at > 0.0 && now - self.last_click_at <= 2.4 {
            self.click_streak = self.click_streak.saturating_add(1);
        } else {
            self.click_streak = 1;
        }
        self.last_click_at = now;
        let act = match self.click_streak {
            1 => CuteAction::Pet,
            2 => CuteAction::SparkleEyes,
            3 => CuteAction::HeartEyes,
            _ => CuteAction::PuffUp,
        };
        self.trigger_action(act, now, true);
        act
    }

    /// Music-context action selector (strictly context-locked during playback):
    /// - Rain songs -> `RainUmbrella` ("cầm ô che mưa rơi")
    /// - Very sad songs -> `WaterfallCry` ("khóc hết nước mắt") (or `PlayPiano` on piano ballads)
    /// - Instrument-matched tracks -> `PlayGuitar`, `PlayPiano`, `PlayDrums`, `PlayTrumpet` (and `Mood::Dj` for DJ/remix!)
    /// - Upbeat / energetic tracks -> `Lightstick` (plus `PlayDrums` / `PlayGuitar` on strong rhythmic beats!)
    /// - Chill / melodic fallback tracks -> live-DSP matched `PlayPiano` / `PlayTrumpet` / `PlayGuitar`!
    pub fn pick_music_context_action(&mut self) -> Option<CuteAction> {
        // 1. Rain songs take top visual priority (`RainUmbrella`)
        if self.track_is_rainy {
            return Some(CuteAction::RainUmbrella);
        }
        // 2. Explicit musical instrument detected from title / artist / album / cloud genre
        match self.track_instrument {
            TrackInstrument::Guitar => return Some(CuteAction::PlayGuitar),
            TrackInstrument::Drums => return Some(CuteAction::PlayDrums),
            TrackInstrument::Trumpet => return Some(CuteAction::PlayTrumpet),
            TrackInstrument::Piano => {
                if self.mood == Mood::Sad && self.track_vibe_score <= -2.6 && self.next_rand() < 0.45 {
                    return Some(CuteAction::WaterfallCry);
                }
                return Some(CuteAction::PlayPiano);
            }
            TrackInstrument::Dj => {
                // DJ / remix tracks alternate between Mochi's upgraded DJ turntable (`Mood::Dj`) & `Lightstick`!
                if self.mood == Mood::Dj && self.next_rand() < 0.55 {
                    return Some(CuteAction::Lightstick);
                }
                return None;
            }
            TrackInstrument::None => {}
        }
        // 3. Very sad tracks -> `WaterfallCry`
        if (self.mood == Mood::Sad && self.track_vibe_score <= -2.2)
            || (self.track_vibe == SongVibe::SadBallad && self.track_vibe_score <= -2.6)
        {
            return Some(CuteAction::WaterfallCry);
        }
        // 4. Upbeat / hyper / energetic tracks -> `Lightstick`, `PlayDrums` (strong kick beat), or `PlayGuitar`
        if matches!(self.mood, Mood::Edm | Mood::Disco | Mood::Dj)
            || (self.effective_vibe() == SongVibe::UpbeatParty
                && (self.danceability >= 0.45 || self.track_vibe_score >= 2.0))
        {
            let r = self.next_rand();
            if self.smooth_bass >= 0.36 && self.beat_confidence >= 0.38 && r < 0.34 {
                return Some(CuteAction::PlayDrums);
            }
            return Some(CuteAction::Lightstick);
        }
        // 5. Chill / melodic songs with live audio energy -> smoothly showcase Piano / Trumpet / Guitar!
        if self.mood == Mood::Chill && self.smooth_energy >= 0.14 {
            let r = self.next_rand();
            if self.smooth_high > self.smooth_mid * 0.92 && r < 0.38 {
                return Some(CuteAction::PlayTrumpet);
            } else if r < 0.68 {
                return Some(CuteAction::PlayPiano);
            } else {
                return Some(CuteAction::PlayGuitar);
            }
        }
        None
    }

    /// Shuffle-bag picker for non-music contextual & playful animations so every idle state
    /// appears randomly and evenly without clashing with music-locked animations.
    fn pick_idle_action(&mut self) -> CuteAction {
        const IDLE_POOL: &[CuteAction] = &[
            CuteAction::ChristmasTree,
            CuteAction::CozyScarf,
            CuteAction::HoldKnife,
            CuteAction::Confused,
            CuteAction::LowBattery,
            CuteAction::SoulBurn,
            CuteAction::SickBlanket,
            CuteAction::BubbleBath,
            CuteAction::ToiletTime,
            CuteAction::Fishbowl,
            CuteAction::PushCup,
            CuteAction::PuffUp,
            CuteAction::CardboardBox,
            CuteAction::YarnBall,
            CuteAction::ToiletPaper,
            CuteAction::EatPizza,
            CuteAction::SparkleEyes,
            CuteAction::HeartEyes,
            CuteAction::Wash,
            CuteAction::Knead,
            CuteAction::Stretch,
            CuteAction::EarTwitch,
            CuteAction::Pounce,
            CuteAction::LeftPaw,
            CuteAction::RightPaw,
            CuteAction::BothPaws,
        ];
        let n = IDLE_POOL.len();
        if self.idle_action_bag.is_empty() || self.idle_action_bag.iter().any(|&idx| idx >= n) {
            self.idle_action_bag = (0..n).collect();
            for i in (1..n).rev() {
                let j = ((self.next_rand() * (i + 1) as f32) as usize).min(i);
                self.idle_action_bag.swap(i, j);
            }
        }
        let chosen_idx = self.idle_action_bag.pop().unwrap_or(0);
        IDLE_POOL[chosen_idx.min(n - 1)]
    }

    /// Wake Mochi immediately out of Sleep / DeepSleep back to its normal awake state.
    pub fn wake(&mut self, now: f64, show_wake_bubble: bool) {
        let was_asleep = matches!(self.mood, Mood::Sleep | Mood::DeepSleep);
        self.paused_since = Some(now);
        self.sleep_snoozed_until = now + 45.0;
        if was_asleep {
            self.mood = Mood::Idle;
            let line = self.pick_unique(
                "bp-wake",
                &[
                    "Ơ... tỉnh rồi nè! ✦",
                    "Mochi dậy rồi đây, nghe nhạc tiếp nha~",
                    "Vừa chợp mắt chút xíu, sẵn sàng rồi ♪",
                    "Meow~ có mặt ngay đây!",
                    "Tỉnh táo liền rồi nè~",
                ],
            );
            if show_wake_bubble {
                self.speak_breakpoint(line, now, 3.2, true);
            } else {
                self.speech_text = line;
            }
            if self.active_action.is_none() {
                self.active_action = Some((CuteAction::EarTwitch, now));
            }
        }
    }

    pub fn on_like(&mut self) {
        let now = self.last_now;
        self.wake(now, false);
        self.love_until = now + 3.6;
        self.active_action = None;
        let line = self.compose_contextual_line(Mood::Love, None);
        self.speak_breakpoint(line, now, 3.2, true);
        let heart_count = if self.next_rand() < 0.5 { 2 } else { 3 };
        let cols = [hex(0xF396D8), hex(0xFFB7E4), hex(0xC49BFF)];
        for i in 0..heart_count {
            let sym = if i == 1 && self.next_rand() < 0.45 { "♡" } else { "♥" };
            let col = cols[i % cols.len()];
            let x = 0.20 + self.next_rand() * 0.60;
            let delay = i as f64 * (0.14 + self.next_rand() as f64 * 0.08);
            self.spawn_particle(sym, col, now + delay, 2.0, x, 0.22, 12.2, false);
        }
    }

    pub fn on_save_library(&mut self) {
        let now = self.last_now;
        self.wake(now, false);
        self.trigger_action(CuteAction::Starstruck, now, true);
    }

    pub fn on_skip(&mut self) {
        let now = self.last_now;
        self.wake(now, false);
        self.skip_times.retain(|&t| now - t < 6.0);
        self.skip_times.push(now);
        if self.skip_times.len() >= 3 {
            self.skip_times.clear();
            self.trigger_action(CuteAction::Grumpy, now, true);
        }
    }

    pub fn on_crossfade_transition(&mut self) {
        let now = self.last_now;
        self.wake(now, false);
        self.dj_until = now + 4.2;
        self.active_action = None;
    }

    fn spawn_particle(&mut self, text: &'static str, color: Color32, born: f64, lifetime: f64, x_norm: f32, y_norm: f32, size_px: f32, teardrop: bool) {
        if self.particles.len() >= 12 {
            self.particles.remove(0);
        }
        let is_word = text.chars().count() > 1;
        // Unified organic random sizing: symbols (notes, hearts, sparkles) vary visibly from small to bold,
        // while short word callouts ("MEOW!", "prrr~", "haaa~") vary subtly so they remain crisp & readable.
        let size_scale = if teardrop {
            0.85 + self.next_rand() * 0.35
        } else if is_word {
            0.94 + self.next_rand() * 0.16
        } else {
            0.72 + self.next_rand() * 0.68
        };
        let final_size = (size_px * size_scale).clamp(7.5, 18.5);
        let final_life = lifetime * (0.86 + self.next_rand() as f64 * 0.28);
        let dx_end = (self.next_rand() - 0.5) * 30.0;
        let rise_px = 30.0 + self.next_rand() * 18.0;
        let sway_amp = 2.4 + self.next_rand() * 4.4;
        let sway_phase = self.next_rand() * TAU;
        self.particles.push(Particle {
            text,
            color,
            born,
            lifetime: final_life,
            x_norm,
            y_norm,
            dx_end,
            rise_px,
            sway_amp,
            sway_phase,
            size_px: final_size,
            teardrop,
        });
    }

    /// Effective vibe combining Tier-1 semantic + cloud-intel prior with sustained real-time audio proof.
    pub fn effective_vibe(&self) -> SongVibe {
        match self.track_vibe {
            SongVibe::SadBallad => SongVibe::SadBallad,
            SongVibe::UpbeatParty => SongVibe::UpbeatParty,
            SongVibe::ChillGroove => {
                let live_bpm = if self.track_official_bpm > 0.0 {
                    self.track_official_bpm
                } else {
                    60.0 / self.beat_sec.clamp(0.32, 0.95)
                };
                if self.danceability >= 0.50 && (self.beat_confidence >= 0.38 || live_bpm >= 110.0) {
                    SongVibe::UpbeatParty
                } else if self.danceability <= 0.22 && self.beat_confidence < 0.28 && self.smooth_energy < 0.26 && self.smooth_high < self.smooth_mid * 0.78 {
                    SongVibe::SadBallad
                } else {
                    SongVibe::ChillGroove
                }
            }
        }
    }

    /// Effective Disco affinity: true from metadata/lyrics/Apple Music genre OR live 108–130 BPM 4-on-the-floor + hi-hat groove!
    fn effective_disco_affinity(&self) -> bool {
        if self.track_disco_affinity {
            return true;
        }
        let live_bpm = if self.track_official_bpm > 0.0 {
            self.track_official_bpm
        } else {
            60.0 / self.beat_sec.clamp(0.32, 0.95)
        };
        self.track_vibe != SongVibe::SadBallad
            && (108.0..=130.0).contains(&live_bpm)
            && self.beat_confidence >= 0.44
            && self.smooth_bass >= 0.26
            && self.smooth_high >= 0.20
    }

    /// Update state machine, 3-band DSP / BPM / danceability, breakpoint speech, and particles.
    pub fn tick(&mut self, sig: Signals, now: f64) {
        let dt = if self.last_now > 0.0 { (now - self.last_now).clamp(0.001, 0.08) as f32 } else { 1.0 / 60.0 };
        self.last_now = now;
        self.last_dt = dt;
        // Smoothly glide beat period & integrate monotonic phase so BPM updates NEVER teleport animation!
        let target_beat = self.beat_sec.clamp(0.32, 0.95);
        self.smooth_beat_sec += (target_beat - self.smooth_beat_sec) * (1.0 - (-dt * 4.5).exp());
        self.beat_phase += dt as f64 / self.smooth_beat_sec.clamp(0.32, 0.95) as f64;

        // 1. Poll macOS system volume/mute (every 0.65s while playing so 70% / 10% react crisply).
        if sig.playing && now - self.sys_vol_checked_at >= 0.65 {
            self.sys_vol_checked_at = now;
            if let Some((vol, muted)) = read_system_volume() {
                self.sys_vol = vol;
                self.sys_muted = muted;
            }
        }

        // 2. Track change reset + 3-band DSP + kick-onset BPM regularity + Danceability Index.
        if sig.track_id_hash != 0 && sig.track_id_hash != self.last_track_hash {
            self.last_track_hash = sig.track_id_hash;
            self.song_baseline = 0.24;
            self.music_phase = MusicPhase::Normal;
            self.phase_changed_at = now;
            self.phase_candidate = None;
            self.beat_intervals = [0.5; 8];
            self.beat_count = 0;
            self.beat_confidence = 0.0;
            self.danceability = match self.track_vibe {
                SongVibe::SadBallad => 0.14,
                SongVibe::ChillGroove => 0.34,
                SongVibe::UpbeatParty => 0.64,
            };
            // Preserve the track's semantic preferred `party_style` (Disco / Dj / Edm) set by `sync_track_context`.
            if !self.track_disco_affinity && self.track_vibe == SongVibe::ChillGroove {
                self.party_style = self.pick_party_style(false);
            }
            self.climax_reroll_at = now + 12.0 + self.next_rand() as f64 * 6.0;
            self.next_music_action_at = now + 4.5 + self.next_rand() as f64 * 4.0;
            if sig.lyrics_open && sig.spatial_or_ai {
                self.combo_pick_lyrics = self.next_rand() >= 0.5;
                self.combo_switch_at = now + 11.0 + self.next_rand() as f64 * 7.0;
            }
        }

        let alpha = 1.0 - (-dt * 4.0).exp();
        let flux_raw = (sig.bass_energy - self.prev_bass).max(0.0);
        self.smooth_bass += (sig.bass_energy - self.smooth_bass) * alpha;
        self.smooth_mid += (sig.mid_energy - self.smooth_mid) * alpha;
        self.smooth_high += (sig.high_energy - self.smooth_high) * alpha;
        self.smooth_energy += (sig.overall_energy - self.smooth_energy) * alpha;
        self.smooth_flux += (flux_raw - self.smooth_flux) * (1.0 - (-dt * 2.5).exp());

        // Calibrated to Spectrum::shown's attack/release smoothing (`+0.032` rise on real kick drums).
        if sig.playing && sig.bass_energy > 0.24 && flux_raw > 0.032 && sig.bass_energy > self.smooth_bass * 1.05 && now - self.last_beat_at > 0.27 {
            let delta = (now - self.last_beat_at) as f32;
            if (0.28..=0.95).contains(&delta) {
                let slot = self.beat_count % self.beat_intervals.len();
                self.beat_intervals[slot] = delta;
                self.beat_count += 1;
                let filled = self.beat_count.min(self.beat_intervals.len());
                if filled >= 3 {
                    let mut sorted = [0.5f32; 8];
                    sorted[..filled].copy_from_slice(&self.beat_intervals[..filled]);
                    sorted[..filled].sort_by(|a, b| a.total_cmp(b));
                    let med = sorted[filled / 2];
                    let avg_dev = sorted[..filled].iter().map(|v| (v - med).abs()).sum::<f32>() / filled as f32;
                    let regularity = (1.0 - (avg_dev / med.max(0.25)) * 2.2).clamp(0.0, 1.0);
                    if self.track_official_bpm <= 0.0 {
                        self.beat_sec = self.beat_sec * 0.75 + med * 0.25;
                    }
                    self.beat_confidence = self.beat_confidence * 0.70 + regularity * 0.30;
                }
            }
            self.last_beat_at = now;
        } else if sig.playing && now - self.last_beat_at > 2.2 {
            // Decay beat confidence smoothly during beatless ballad / ambient passages.
            self.beat_confidence *= (-dt * 0.55).exp();
        }
        self.prev_bass = sig.bass_energy;

        if sig.playing && sig.overall_energy > 0.015 {
            self.listen_secs_total += dt as f64;
            let bpm = if self.track_official_bpm > 0.0 {
                self.track_official_bpm
            } else {
                (60.0 / self.beat_sec.clamp(0.32, 0.95)).clamp(60.0, 190.0)
            };
            let bpm_factor = ((bpm - 88.0) / 40.0).clamp(0.0, 1.0);
            let bass_over_mid = (self.smooth_bass / (self.smooth_mid + 0.14)).clamp(0.0, 1.8) / 1.8;
            let flux_factor = (self.smooth_flux * 14.0).clamp(0.0, 1.0);
            let conf_eff = if self.track_official_bpm >= 108.0 { self.beat_confidence.max(0.65) } else { self.beat_confidence };
            let inst_dance = (0.36 * bpm_factor + 0.28 * conf_eff + 0.22 * bass_over_mid + 0.14 * flux_factor).clamp(0.0, 1.0);
            self.danceability += (inst_dance - self.danceability) * (1.0 - (-dt * 0.95).exp());

            // Slow ~7.5s song loudness baseline adapts to both quiet ballads and loud mastered tracks.
            let slow_a = 1.0 - (-dt * 0.14).exp();
            self.song_baseline = (self.song_baseline + (self.smooth_energy - self.song_baseline) * slow_a).clamp(0.10, 0.72);
            let raw_phase = classify_music_phase(self.smooth_bass, self.smooth_energy, self.song_baseline, self.danceability);
            if raw_phase == self.music_phase {
                self.phase_candidate = None;
            } else {
                let can_leave = now - self.phase_changed_at >= 3.2;
                match self.phase_candidate {
                    Some((cand, since)) if cand == raw_phase => {
                        let confirm_secs = if raw_phase == MusicPhase::Climax { 1.1 } else { 1.8 };
                        if can_leave && now - since >= confirm_secs {
                            self.music_phase = raw_phase;
                            self.phase_changed_at = now;
                            self.phase_candidate = None;
                            if raw_phase == MusicPhase::Climax && !self.track_disco_affinity {
                                self.party_style = self.pick_party_style(false);
                                self.climax_reroll_at = now + 11.0 + self.next_rand() as f64 * 6.0;
                            }
                        }
                    }
                    _ => self.phase_candidate = Some((raw_phase, now)),
                }
            }
            if self.music_phase == MusicPhase::Climax && !self.track_disco_affinity && now >= self.climax_reroll_at {
                self.party_style = self.pick_party_style(true);
                self.climax_reroll_at = now + 11.0 + self.next_rand() as f64 * 6.0;
            }
        } else if !sig.playing {
            self.music_phase = MusicPhase::Normal;
            self.phase_candidate = None;
        }

        // 2b. Spatial / AI Sound toggle pulse (8.5s celebration when switched ON, never permanently shadowing song emotion!)
        // plus random alternation when BOTH Lyrics + Spatial/AI Audio are enabled simultaneously.
        if sig.spatial_or_ai && !self.prev_spatial_or_ai && now > 2.0 {
            self.spatial_boost_until = now + 8.5;
        }
        self.prev_spatial_or_ai = sig.spatial_or_ai;
        // Whenever Lyrics are open while playing, periodically alternate between Karaoke (`Mood::Lyrics`)
        // and live music-reactive moods (Disco / EDM / DJ / Sad / Chill / Spatial) so Mochi never gets
        // stuck indefinitely in Karaoke animation!
        let lyrics_cycle_now = sig.playing && sig.lyrics_open;
        if lyrics_cycle_now {
            if !self.combo_active || now >= self.combo_switch_at {
                self.combo_pick_lyrics = if self.combo_active {
                    // Alternate smoothly (~80% flip rate) so Mochi regularly mixes singing with dancing/vibing.
                    if self.next_rand() < 0.80 { !self.combo_pick_lyrics } else { self.combo_pick_lyrics }
                } else {
                    // Start briefly with Karaoke when freshly opening Lyrics, then flow into song moods.
                    true
                };
                self.combo_switch_at = now + 8.0 + self.next_rand() as f64 * 6.0;
            }
        }
        self.combo_active = lyrics_cycle_now;

        // 3. Detect play/pause transitions & wake immediately from sleep on any user interaction.
        if sig.user_interacted || sig.searching || sig.shazam_listening {
            if matches!(self.mood, Mood::Sleep | Mood::DeepSleep) {
                self.wake(now, true);
            } else if !sig.playing {
                self.paused_since = Some(now);
            }
        }
        if sig.playing {
            if !self.was_playing {
                if matches!(self.mood, Mood::Sleep | Mood::DeepSleep) {
                    self.wake(now, false);
                    self.trigger_action(CuteAction::EarTwitch, now, false);
                } else if self.paused_since.is_some_and(|t| now - t > 18.0) && self.active_action.is_none() {
                    self.trigger_action(CuteAction::EarTwitch, now, false);
                }
            }
            self.paused_since = None;
        } else if self.paused_since.is_none() {
            self.paused_since = Some(now);
        }
        self.was_playing = sig.playing;

        // 4. Resolve Context-Locked Mood (Tier-1 Vibe + Tier-2 DSP + App State).
        let idle_secs = self.paused_since.map_or(0.0, |t| (now - t).max(0.0));
        let mut eff_sig = sig;
        if now < self.sleep_snoozed_until {
            eff_sig.sleep_timer_on = false;
        }
        let eff_vibe = self.effective_vibe();
        let eff_disco = self.effective_disco_affinity();
        let next_mood = resolve_mood(
            eff_sig,
            idle_secs,
            self.sys_vol,
            self.sys_muted,
            eff_vibe,
            self.track_vibe_score,
            eff_disco,
            self.music_phase,
            self.danceability,
            self.party_style,
            self.combo_pick_lyrics,
            now < self.love_until,
            now < self.dj_until,
            now < self.spatial_boost_until,
        );
        let mood_changed = next_mood != self.mood;
        if mood_changed {
            self.mood = next_mood;
            if matches!(next_mood, Mood::Offline | Mood::Shazam | Mood::MaxVol) {
                self.active_action = None;
            }
        }

        // 5. Complete finished cute action.
        if let Some((act, started)) = self.active_action
            && now - started >= action_duration(act)
        {
            self.active_action = None;
        }

        // 5b. Breakpoint-Only Smart Speech Engine (zero periodic spam!).
        if sig.window_focused && !matches!(self.mood, Mood::Sleep | Mood::DeepSleep) {
            // Breakpoint 1: Startup / Time-of-day greeting (once per session, ~1.5s after launch).
            if !self.greeted_startup && now >= 1.5 {
                self.greeted_startup = true;
                let line = match sig.local_hour {
                    5..=10 => self.pick_unique("bp-morning", &[
                        "Chào buổi sáng, lên nhạc mở ngày mới nha ✦",
                        "Sáng nay nghe gì cho tỉnh táo đây ♪",
                        "Nắng lên rồi, bật playlist nhẹ nhàng nhé~",
                    ]),
                    11..=13 => self.pick_unique("bp-noon", &[
                        "Nghỉ trưa thư giãn chút cùng âm nhạc nha~",
                        "Trưa rồi, bật nhạc êm êm cho dễ chịu ♪",
                    ]),
                    14..=17 => self.pick_unique("bp-afternoon", &[
                        "Chiều rồi, lên nhạc giữ tập trung nào ✦",
                        "Nghe chút nhạc cho buổi chiều trôi nhanh nha~",
                    ]),
                    18..=22 => self.pick_unique("bp-evening", &[
                        "Tối rồi, thả lỏng nghe nhạc thôi ♪",
                        "Hôm nay thế nào? Để âm nhạc xoa dịu nhé~",
                    ]),
                    _ => self.pick_unique("bp-night", &[
                        "Khuya rồi đó, nghe nhạc nhẹ cho dễ ngủ nhé~",
                        "Đêm muộn nghe nhạc thấm hơn hẳn luôn...",
                        "Muộn rồi, Mochi thức nghe cùng bạn một chút ♥",
                    ]),
                };
                self.speak_breakpoint(line, now, 3.8, false);
            } else if sig.is_late_night && !self.announced_late_night && now >= 30.0 {
                self.announced_late_night = true;
                let line = self.pick_unique("bp-late-shift", &[
                    "Khuya rồi đó, nghe nhẹ thôi kẻo khó ngủ nha~",
                    "Quá 23 giờ rồi, nhớ ngủ sớm nhé bạn ơi ♥",
                ]);
                self.speak_breakpoint(line, now, 3.8, false);
            }

            // Breakpoint 2: High-priority system/alert mood changes (Search/Shazam, MaxVol, Offline).
            if mood_changed && matches!(self.mood, Mood::Offline | Mood::Shazam | Mood::MaxVol) {
                let line = self.compose_contextual_line(self.mood, None);
                let urgent_alert = matches!(self.mood, Mood::Offline | Mood::Shazam);
                self.speak_breakpoint(line, now, 3.4, urgent_alert);
            }

            // Breakpoint 3: Track intro context (~2.0s into a new song: replay / liked favorite / sharp vibe shift).
            if sig.playing
                && self.ctx_track_hash != 0
                && !self.track_intro_announced
                && now - self.track_started_at >= 2.0
            {
                self.track_intro_announced = true;
                let replays = self.track_play_counts.get(&self.ctx_track_hash).copied().unwrap_or(1);
                let artist = self.track_artist_short.clone();
                let sharp_shift = self.prev_track_vibe.is_some_and(|prev| {
                    matches!(
                        (prev, eff_vibe),
                        (SongVibe::UpbeatParty, SongVibe::SadBallad) | (SongVibe::SadBallad, SongVibe::UpbeatParty)
                    )
                });
                let intro_line = if replays >= 2 {
                    let tmpl = self.pick_unique(
                        "bp-replay",
                        &[
                            "Nghe lại lần {n} rồi, dính bài này quá ha~",
                            "Replay lần {n}! Công nhận bài này cuốn thật ♪",
                            "Lần thứ {n} rồi vẫn thấy hay luôn ✦",
                        ],
                    );
                    Some(tmpl.replace("{n}", &replays.to_string()))
                } else if self.track_liked && !artist.is_empty() {
                    let tmpl = self.pick_unique(
                        "bp-fav-artist",
                        &[
                            "Bài tủ của {a} lên sóng rồi kìa ♥",
                            "Lại là {a} nữa, đúng gu quá luôn~",
                            "Bật trúng bài ruột của {a} rồi nè ✦",
                        ],
                    );
                    Some(tmpl.replace("{a}", &artist))
                } else if sharp_shift {
                    match eff_vibe {
                        SongVibe::SadBallad => Some(self.pick_unique(
                            "bp-shift-sad",
                            &[
                                "Đổi mood sang chậm lắng một chút nha...",
                                "Chuyển sang nhạc sâu lắng liền ta~",
                                "Dịu nhịp lại, nghe thấm từng câu nhé...",
                            ],
                        )),
                        SongVibe::UpbeatParty => Some(self.pick_unique(
                            "bp-shift-party",
                            &[
                                "Đổi gió lên nhịp chút cho tỉnh táo nào! ♪",
                                "Chuyển mode sôi động liền, cháy quá ✦",
                                "Nâng mood lên nào, beat này bắt tai ghê!",
                            ],
                        )),
                        SongVibe::ChillGroove => None,
                    }
                } else {
                    None
                };
                if let Some(line) = intro_line {
                    self.speak_breakpoint(line, now, 3.6, false);
                }
            }

            // Breakpoint 4: First real Climax / Drop of the song (at most ONCE per track).
            if sig.playing
                && mood_changed
                && !self.track_drop_announced
                && matches!(self.mood, Mood::Edm | Mood::Dj | Mood::Disco)
                && self.music_phase == MusicPhase::Climax
            {
                self.track_drop_announced = true;
                let line = self.compose_contextual_line(self.mood, None);
                self.speak_breakpoint(line, now, 3.4, false);
            }

            // Breakpoint 5: Continuous listening session milestones (30m, 60m, 120m).
            let mins = (self.listen_secs_total / 60.0) as u32;
            let next_milestone = if self.last_milestone_mins < 30 && mins >= 30 {
                Some(30)
            } else if self.last_milestone_mins < 60 && mins >= 60 {
                Some(60)
            } else if self.last_milestone_mins < 120 && mins >= 120 {
                Some(120)
            } else {
                None
            };
            if let Some(m) = next_milestone {
                self.last_milestone_mins = m;
                let line = match m {
                    30 => self.pick_unique("bp-30m", &[
                        "Nghe liền 30 phút rồi, nhấp ngụm nước nha~",
                        "Nửa tiếng trôi vèo qua cùng nhạc hay ♪",
                    ]),
                    60 => self.pick_unique("bp-60m", &[
                        "Cả tiếng đồng hồ rồi đó, thư giãn mắt xíu nhé ♥",
                        "Nghe liền 1 tiếng rồi, nghỉ tai vài phút cũng tốt nha~",
                    ]),
                    _ => self.pick_unique("bp-120m", &[
                        "2 tiếng nghe nhạc liền tù tì, đam mê quá trời ♥",
                        "Lâu rồi đó, đứng dậy vươn vai một cái nào~",
                    ]),
                };
                self.speak_breakpoint(line, now, 4.0, false);
            }
        }

        // 6. Smart Context Mapping:
        //    - While PLAYING: trigger music-locked contextual animations (`RainUmbrella` for rain songs,
        //      `WaterfallCry` for very sad songs, `Lightstick` ONLY for energetic/upbeat songs).
        //    - While IDLE (not playing): randomize cleanly among all non-music contextual animations!
        if self.next_idle_action_at == 0.0 {
            self.next_idle_action_at = now + 6.5 + self.next_rand() as f64 * 4.0;
        }
        if self.next_music_action_at == 0.0 {
            self.next_music_action_at = now + 5.0 + self.next_rand() as f64 * 4.0;
        }
        if self.auto_idle
            && sig.playing
            && self.active_action.is_none()
            && !matches!(
                self.mood,
                Mood::Offline | Mood::Shazam | Mood::MaxVol | Mood::Loading | Mood::Sleep | Mood::DeepSleep
            )
            && now >= self.next_music_action_at
        {
            if self.track_instrument == TrackInstrument::Dj && self.mood != Mood::Dj && now >= self.dj_until {
                // Boost directly into Mochi's upgraded Image-1 DJ turntable mode on DJ/remix tracks!
                self.dj_until = now + 8.5;
                self.next_music_action_at = now + 10.5 + self.next_rand() as f64 * 5.0;
            } else if let Some(music_act) = self.pick_music_context_action() {
                self.trigger_action(music_act, now, false);
                self.next_music_action_at = now + action_duration(music_act) + 10.0 + self.next_rand() as f64 * 7.0;
            } else {
                self.next_music_action_at = now + 4.0 + self.next_rand() as f64 * 3.0;
            }
        }
        if self.auto_idle && !sig.playing && self.mood == Mood::Idle && self.active_action.is_none() && now >= self.next_idle_action_at {
            let pwr = crate::fullscreen::power_state();
            let chosen = if pwr.low_power_mode && self.next_rand() < 0.35 {
                CuteAction::LowBattery
            } else if pwr.thermal_high && self.next_rand() < 0.35 {
                CuteAction::SoulBurn
            } else {
                self.pick_idle_action()
            };
            self.trigger_action(chosen, now, false);
            self.next_idle_action_at = now + action_duration(chosen) + 6.5 + self.next_rand() as f64 * 4.5;
        } else if sig.playing {
            self.next_idle_action_at = now + 6.5 + self.next_rand() as f64 * 4.0;
        }

        // 7. Physical Cat Cursor eyelid blink timing is stepped in `paint_on_toolbar` once gaze & hover update.

        // 7b. Autonomous Cat Cursor single-ear radar twitches & subtle idle eye micro-saccades.
        if self.next_ear_flick_at == 0.0 {
            self.next_ear_flick_at = now + 2.4 + self.next_rand() as f64 * 3.2;
        }
        if now >= self.next_ear_flick_at {
            if !matches!(self.mood, Mood::Sleep | Mood::DeepSleep) {
                let left = self.next_rand() < 0.5;
                let mag = 11.0 + self.next_rand() * 9.0;
                if left {
                    self.ear_flick_l = -mag;
                    self.ear_flick_r = 0.0;
                } else {
                    self.ear_flick_l = 0.0;
                    self.ear_flick_r = mag;
                }
                self.ear_flick_until = now + 0.16;
            }
            self.next_ear_flick_at = now + 2.6 + self.next_rand() as f64 * 4.0;
        }
        if now >= self.ear_flick_until {
            self.ear_flick_l = 0.0;
            self.ear_flick_r = 0.0;
        }
        if self.next_saccade_at == 0.0 {
            self.next_saccade_at = now + 1.8 + self.next_rand() as f64 * 2.5;
        }
        if now >= self.next_saccade_at {
            if matches!(self.mood, Mood::Idle | Mood::Chill | Mood::Shazam | Mood::Loading) && self.active_action.is_none() {
                self.saccade_x = (self.next_rand() - 0.5) * 0.44;
                self.saccade_y = (self.next_rand() - 0.5) * 0.28;
            } else {
                self.saccade_x = 0.0;
                self.saccade_y = 0.0;
            }
            self.next_saccade_at = now + 1.9 + self.next_rand() as f64 * 3.1;
        }

        // 8. Ambient mood particles (unified random big/small sizes, organic cadence, crisp-then-fade).
        self.particles.retain(|p| now < p.born + p.lifetime);
        if self.active_action.is_none() && now >= self.next_particle_at {
            match self.mood {
                Mood::Chill => {
                    let sym = self.pick(&["♪", "♫", "♬"]);
                    let cols = [hex(0x94B8FF), hex(0xC49BFF), hex(0xF4ECFF)];
                    let c = cols[(self.next_rand() * cols.len() as f32) as usize % cols.len()];
                    let x = 0.22 + self.next_rand() * 0.56;
                    self.spawn_particle(sym, c, now, 2.0, x, 0.20, 12.0, false);
                    self.next_particle_at = now + 0.85 + self.next_rand() as f64 * 0.45;
                }
                Mood::Edm => {
                    let sym = self.pick(&["✦", "♫", "♪"]);
                    let cols = [hex(0x5E8BFF), hex(0xC49BFF), hex(0xF396D8), hex(0xF4ECFF)];
                    let c = cols[(self.next_rand() * cols.len() as f32) as usize % cols.len()];
                    let x = 0.18 + self.next_rand() * 0.64;
                    self.spawn_particle(sym, c, now, 1.75, x, 0.18, 12.2, false);
                    self.next_particle_at = now + 0.55 + self.next_rand() as f64 * 0.35;
                }
                Mood::Love => {
                    // Keep flying hearts airy and capped at 2–3 simultaneous hearts.
                    let active_hearts = self.particles.iter().filter(|p| p.text == "♥" || p.text == "♡").count();
                    if active_hearts < 3 {
                        let sym = self.pick(&["♥", "♥", "♡"]);
                        let cols = [hex(0xF396D8), hex(0xFFB7E4), hex(0xC49BFF)];
                        let c = cols[(self.next_rand() * cols.len() as f32) as usize % cols.len()];
                        let x = 0.20 + self.next_rand() * 0.60;
                        self.spawn_particle(sym, c, now, 1.95, x, 0.20, 12.2, false);
                    }
                    self.next_particle_at = now + 0.85 + self.next_rand() as f64 * 0.45;
                }
                Mood::Lyrics => {
                    let sym = self.pick(&["♪", "♫", "♬", "✦"]);
                    let cols = [hex(0xFFFFFF), hex(0xFFA6D6), hex(0xC49BFF), hex(0x94B8FF)];
                    let c = cols[(self.next_rand() * cols.len() as f32) as usize % cols.len()];
                    let x = 0.24 + self.next_rand() * 0.52;
                    self.spawn_particle(sym, c, now, 1.9, x, 0.20, 12.0, false);
                    self.next_particle_at = now + 0.58 + self.next_rand() as f64 * 0.36;
                }
                Mood::Dj => {
                    let sym = self.pick(&["⚡", "♫", "✦"]);
                    let cols = [hex(0x2D5BFF), hex(0xFFA6D6), hex(0xFFFFFF)];
                    let c = cols[(self.next_rand() * cols.len() as f32) as usize % cols.len()];
                    let x = 0.18 + self.next_rand() * 0.64;
                    self.spawn_particle(sym, c, now, 1.65, x, 0.20, 11.8, false);
                    self.next_particle_at = now + 0.55 + self.next_rand() as f64 * 0.35;
                }
                Mood::Disco => {
                    let sym = self.pick(&["✦", "♪", "♫", "•"]);
                    let cols = [hex(0x94B8FF), hex(0xC49BFF), hex(0xF396D8), hex(0xFFFFFF)];
                    let c = cols[(self.next_rand() * cols.len() as f32) as usize % cols.len()];
                    let x = 0.14 + self.next_rand() * 0.72;
                    self.spawn_particle(sym, c, now, 1.85, x, 0.24, 11.6, false);
                    self.next_particle_at = now + 0.54 + self.next_rand() as f64 * 0.36;
                }
                Mood::Sleep | Mood::DeepSleep => {
                    // Cat Cursor rhythmic 3-Z sleep animation is rendered directly in `paint_sleep_zzz`.
                    self.next_particle_at = now + 0.8;
                }
                Mood::Sad => {
                    // Eye-anchored shimmering lower-rim tears & rolling teardrops are rendered directly in `paint_eyes`.
                    self.next_particle_at = now + 0.8;
                }
                _ => {
                    self.next_particle_at = now + 0.8;
                }
            }
        }
    }
}

/// Adaptive intra-song dynamics classifier (energy + acoustic danceability).
pub fn classify_music_phase(smooth_bass: f32, smooth_energy: f32, song_baseline: f32, danceability: f32) -> MusicPhase {
    let base = song_baseline.clamp(0.10, 0.72);
    let climax_abs = (smooth_bass > 0.44 || smooth_energy > 0.50) && danceability >= 0.40;
    let climax_rel = smooth_energy > 0.28 && (smooth_energy > base * 1.26 || smooth_bass > base * 1.42) && danceability >= 0.36;
    if climax_abs || climax_rel {
        return MusicPhase::Climax;
    }
    let soft_abs = smooth_energy > 0.01 && smooth_energy < 0.19 && smooth_bass < 0.22;
    let soft_rel = smooth_energy > 0.01 && base > 0.18 && smooth_energy < base * 0.68 && smooth_bass < 0.26;
    if soft_abs || soft_rel {
        return MusicPhase::Soft;
    }
    MusicPhase::Normal
}

/// Pure Context-Locked priority resolver (easy to unit-test).
/// - `SadBallad`: stays deeply emotional (`Sad`) or gentle sway (`Chill`) — NEVER falsely club-dances (`Edm`/`Dj`) on a loud ballad chorus!
/// - `UpbeatParty`: grooves (`Chill`) on verses/breakdowns and fires `Edm`/`Dj` on energetic drops — NEVER falsely turns `Sad` on an EDM intro!
/// - `ChillGroove`: responds naturally to soft/normal/percussive climax passages.
#[allow(clippy::too_many_arguments)]
pub fn resolve_mood(
    sig: Signals,
    idle_secs: f64,
    sys_vol: f32,
    _sys_muted: bool,
    song_vibe: SongVibe,
    vibe_score: f32,
    disco_affinity: bool,
    music_phase: MusicPhase,
    danceability: f32,
    party_style: PartyStyle,
    combo_pick_lyrics: bool,
    love_active: bool,
    dj_active: bool,
    spatial_boost_active: bool,
) -> Mood {
    if sig.offline {
        return Mood::Offline;
    }
    if sig.shazam_listening || sig.searching {
        return Mood::Shazam;
    }
    if sig.buffering {
        return Mood::Loading;
    }
    if sig.playing {
        if sys_vol >= 0.70 {
            return Mood::MaxVol;
        }
        if love_active {
            return Mood::Love;
        }
        if dj_active {
            return Mood::Dj;
        }
        if sig.sleep_timer_on {
            return Mood::Sleep;
        }
        // Spatial/AI Sound celebration pulse when toggled ON (never permanently overshadows song moods!).
        if sig.spatial_or_ai && spatial_boost_active {
            return Mood::Spatial;
        }
        let music_mood = match song_vibe {
            SongVibe::SadBallad => {
                // Sad ballad stays emotionally true even when the vocal chorus gets loud!
                if music_phase == MusicPhase::Soft || vibe_score <= -2.2 || danceability < 0.36 {
                    Mood::Sad
                } else {
                    Mood::Chill
                }
            }
            SongVibe::UpbeatParty => {
                // Disco tracks stay locked to Mood::Disco throughout groove & chorus/climax!
                if disco_affinity {
                    Mood::Disco
                } else if music_phase == MusicPhase::Climax || danceability >= 0.50 {
                    party_style.to_mood()
                } else {
                    Mood::Chill
                }
            }
            SongVibe::ChillGroove => {
                if disco_affinity {
                    Mood::Disco
                } else {
                    match music_phase {
                        MusicPhase::Soft => if danceability < 0.34 { Mood::Sad } else { Mood::Chill },
                        MusicPhase::Normal => Mood::Chill,
                        MusicPhase::Climax => {
                            if danceability >= 0.46 {
                                party_style.to_mood()
                            } else {
                                Mood::Chill
                            }
                        }
                    }
                }
            }
        };
        if sig.lyrics_open {
            // During high-energy drops/climax, immediately follow the music (Disco/EDM/DJ/Sad)
            // instead of staying stuck in Karaoke; otherwise alternate smoothly between Karaoke
            // and the song's live mood (or Spatial when both Lyrics + Spatial are on).
            if music_phase == MusicPhase::Climax && matches!(music_mood, Mood::Disco | Mood::Edm | Mood::Dj) {
                return music_mood;
            }
            if combo_pick_lyrics {
                return Mood::Lyrics;
            }
            if sig.spatial_or_ai && matches!(music_mood, Mood::Chill) {
                return Mood::Spatial;
            }
            return music_mood;
        }
        return music_mood;
    }
    // Not playing: Idle -> Sleep -> DeepSleep
    if idle_secs >= 360.0 || (sig.is_late_night && idle_secs >= 120.0) {
        Mood::DeepSleep
    } else if sig.sleep_timer_on || idle_secs >= 180.0 {
        Mood::Sleep
    } else {
        Mood::Idle
    }
}

// ================================================================== macOS System Volume Helper

#[cfg(target_os = "macos")]
fn read_system_volume() -> Option<(f32, bool)> {
    use std::ffi::c_void;

    #[repr(C)]
    struct AudioObjectPropertyAddress {
        selector: u32,
        scope: u32,
        element: u32,
    }

    #[link(name = "CoreAudio", kind = "framework")]
    unsafe extern "C" {
        fn AudioObjectGetPropertyData(
            object_id: u32,
            address: *const AudioObjectPropertyAddress,
            qualifier_data_size: u32,
            qualifier_data: *const c_void,
            io_data_size: *mut u32,
            out_data: *mut c_void,
        ) -> i32;
    }

    const K_AUDIO_OBJECT_SYSTEM_OBJECT: u32 = 1;
    const K_AUDIO_HARDWARE_PROPERTY_DEFAULT_OUTPUT_DEVICE: u32 = u32::from_be_bytes(*b"dOut");
    const K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL: u32 = u32::from_be_bytes(*b"glob");
    const K_AUDIO_OBJECT_PROPERTY_SCOPE_OUTPUT: u32 = u32::from_be_bytes(*b"outp");
    const K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN: u32 = 0;
    const K_AUDIO_HARDWARE_SERVICE_PROPERTY_VIRTUAL_MAIN_VOLUME: u32 = u32::from_be_bytes(*b"vmvc");
    const K_AUDIO_DEVICE_PROPERTY_VOLUME_SCALAR: u32 = u32::from_be_bytes(*b"volm");
    const K_AUDIO_DEVICE_PROPERTY_MUTE: u32 = u32::from_be_bytes(*b"mute");

    unsafe {
        let mut dev: u32 = 0;
        let mut sz = std::mem::size_of::<u32>() as u32;
        let dev_addr = AudioObjectPropertyAddress {
            selector: K_AUDIO_HARDWARE_PROPERTY_DEFAULT_OUTPUT_DEVICE,
            scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
            element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
        };
        if AudioObjectGetPropertyData(K_AUDIO_OBJECT_SYSTEM_OBJECT, &dev_addr, 0, std::ptr::null(), &mut sz, (&mut dev as *mut u32).cast()) != 0 || dev == 0 {
            return None;
        }

        let mut vol: f32 = 0.5;
        let mut vsz = std::mem::size_of::<f32>() as u32;
        let mut got_vol = false;
        for (selector, element) in [
            (K_AUDIO_HARDWARE_SERVICE_PROPERTY_VIRTUAL_MAIN_VOLUME, K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN),
            (K_AUDIO_DEVICE_PROPERTY_VOLUME_SCALAR, K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN),
            (K_AUDIO_DEVICE_PROPERTY_VOLUME_SCALAR, 1),
        ] {
            let addr = AudioObjectPropertyAddress {
                selector,
                scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_OUTPUT,
                element,
            };
            if AudioObjectGetPropertyData(dev, &addr, 0, std::ptr::null(), &mut vsz, (&mut vol as *mut f32).cast()) == 0 {
                got_vol = true;
                break;
            }
        }

        let mut muted_u32: u32 = 0;
        let mut msz = std::mem::size_of::<u32>() as u32;
        let mute_addr = AudioObjectPropertyAddress {
            selector: K_AUDIO_DEVICE_PROPERTY_MUTE,
            scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_OUTPUT,
            element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
        };
        let _ = AudioObjectGetPropertyData(dev, &mute_addr, 0, std::ptr::null(), &mut msz, (&mut muted_u32 as *mut u32).cast());

        if got_vol { Some((vol.clamp(0.0, 1.0), muted_u32 != 0)) } else { None }
    }
}

/// Current local hour (`0..24`), used to let Mochi fall into `DeepSleep` sooner late at night.
#[cfg(unix)]
pub fn local_hour() -> i32 {
    #[repr(C)]
    struct Tm {
        tm_sec: i32,
        tm_min: i32,
        tm_hour: i32,
        tm_mday: i32,
        tm_mon: i32,
        tm_year: i32,
        tm_wday: i32,
        tm_yday: i32,
        tm_isdst: i32,
        tm_gmtoff: isize,
        tm_zone: *const i8,
    }
    unsafe extern "C" {
        fn time(t: *mut isize) -> isize;
        fn localtime_r(timep: *const isize, result: *mut Tm) -> *mut Tm;
    }
    unsafe {
        let mut t: isize = 0;
        time(&mut t);
        let mut out: Tm = std::mem::zeroed();
        if !localtime_r(&t, &mut out).is_null() {
            return out.tm_hour;
        }
    }
    12
}

#[cfg(not(unix))]
pub fn local_hour() -> i32 {
    12
}

#[cfg(not(target_os = "macos"))]
fn read_system_volume() -> Option<(f32, bool)> {
    None
}

// ================================================================== Vector Geometry (Exact SVG Curves)

fn cubic(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], p3: [f32; 2], steps: usize, out: &mut Vec<[f32; 2]>) {
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let u = 1.0 - t;
        let x = u * u * u * p0[0] + 3.0 * u * u * t * p1[0] + 3.0 * u * t * t * p2[0] + t * t * t * p3[0];
        let y = u * u * u * p0[1] + 3.0 * u * u * t * p1[1] + 3.0 * u * t * t * p2[1] + t * t * t * p3[1];
        out.push([x, y]);
    }
}

fn quad(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], steps: usize, out: &mut Vec<[f32; 2]>) {
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let u = 1.0 - t;
        let x = u * u * p0[0] + 2.0 * u * t * p1[0] + t * t * p2[0];
        let y = u * u * p0[1] + 2.0 * u * t * p1[1] + t * t * p2[1];
        out.push([x, y]);
    }
}

fn rotate_around(p: [f32; 2], pivot: [f32; 2], deg: f32) -> [f32; 2] {
    if deg.abs() < 1e-4 {
        return p;
    }
    let (s, c) = deg.to_radians().sin_cos();
    let lx = p[0] - pivot[0];
    let ly = p[1] - pivot[1];
    [pivot[0] + lx * c - ly * s, pivot[1] + lx * s + ly * c]
}

/// Dynamic Bezier-skinned silhouette of authentic Mochi Cat (`viewBox 420x340`, base `y = 260`,
/// center `x = 210`) with independent articulated left & right ears seamlessly fused into the
/// continuous neon outline, plus matching articulated inner-ear triangles.
fn deformed_cat_body(ear_l_deg: f32, ear_r_deg: f32) -> (Vec<[f32; 2]>, [[f32; 2]; 3], [[f32; 2]; 3]) {
    const PL: [f32; 2] = [152.0, 137.5];
    const PR: [f32; 2] = [248.0, 127.5];

    let l_c1 = rotate_around([130.0, 132.0], PL, ear_l_deg * 0.35);
    let l_c2 = rotate_around([131.0, 115.0], PL, ear_l_deg * 0.78);
    let l_tip = rotate_around([138.0, 111.0], PL, ear_l_deg);
    let l_c3 = rotate_around([145.0, 107.0], PL, ear_l_deg * 0.78);
    let l_c4 = rotate_around([161.0, 116.0], PL, ear_l_deg * 0.35);

    let r_c1 = rotate_around([234.0, 106.0], PR, ear_r_deg * 0.35);
    let r_c2 = rotate_around([246.0, 95.0], PR, ear_r_deg * 0.78);
    let r_tip = rotate_around([255.0, 97.0], PR, ear_r_deg);
    let r_c3 = rotate_around([264.0, 99.0], PR, ear_r_deg * 0.78);
    let r_c4 = rotate_around([270.0, 119.0], PR, ear_r_deg * 0.35);

    let mut pts = Vec::with_capacity(50);
    pts.push([144.0, 260.0]);
    cubic([144.0, 260.0], [119.0, 258.0], [106.0, 233.0], [112.0, 200.0], 6, &mut pts);
    cubic([112.0, 200.0], [116.0, 177.0], [128.0, 165.0], [131.0, 151.0], 4, &mut pts);
    cubic([131.0, 151.0], l_c1, l_c2, l_tip, 4, &mut pts);
    cubic(l_tip, l_c3, l_c4, [173.0, 124.0], 4, &mut pts);
    cubic([173.0, 124.0], [188.0, 118.0], [208.0, 116.0], [224.0, 119.0], 5, &mut pts);
    cubic([224.0, 119.0], r_c1, r_c2, r_tip, 4, &mut pts);
    cubic(r_tip, r_c3, r_c4, [272.0, 136.0], 4, &mut pts);
    cubic([272.0, 136.0], [296.0, 152.0], [313.0, 187.0], [310.0, 223.0], 10, &mut pts);
    cubic([310.0, 223.0], [308.0, 247.0], [295.0, 258.0], [276.0, 260.0], 10, &mut pts);
    for i in 1..=4 {
        let t = i as f32 / 5.0;
        pts.push([276.0 + (144.0 - 276.0) * t, 260.0]);
    }

    let inner_l = [
        rotate_around([139.0, 144.0], PL, ear_l_deg * 0.16),
        rotate_around([141.0, 119.0], PL, ear_l_deg * 0.92),
        rotate_around([163.0, 130.0], PL, ear_l_deg * 0.22),
    ];
    let inner_r = [
        rotate_around([232.0, 124.0], PR, ear_r_deg * 0.22),
        rotate_around([254.0, 106.0], PR, ear_r_deg * 0.92),
        rotate_around([263.0, 132.0], PR, ear_r_deg * 0.16),
    ];
    (pts, inner_l, inner_r)
}

#[derive(Clone, Copy)]
struct TailSample {
    c: [f32; 2],
    n: [f32; 2],
    r: f32,
}

struct TailGeometry {
    samples: Vec<TailSample>,
    tip_dir: [f32; 2],
    perimeter_svg: Vec<[f32; 2]>,
}

/// 2D affine bone transform in Mochi's SVG coordinate space (`420x340`).
/// At rest (`pos == rest`, `rot == 0`, `sx == 1`, `sy == 1`), `skin(p) == p` identically.
#[derive(Clone, Copy, Debug)]
struct BoneTransform {
    rest: [f32; 2],
    pos: [f32; 2],
    rot: f32,
    sx: f32,
    sy: f32,
}

impl BoneTransform {
    #[inline]
    fn skin(&self, p: [f32; 2]) -> [f32; 2] {
        let lx = (p[0] - self.rest[0]) * self.sx;
        let ly = (p[1] - self.rest[1]) * self.sy;
        let (s, c) = self.rot.sin_cos();
        [self.pos[0] + lx * c - ly * s, self.pos[1] + lx * s + ly * c]
    }
}

/// 12-bone Forward Kinematics cat skeleton for Mochi:
/// `Root -> SpineLower -> SpineUpper -> Head -> (EarL, EarR)`
/// `SpineLower -> Tail0 -> Tail1 -> Tail2 -> Tail3`
/// `SpineUpper -> (PawL, PawR)`
#[derive(Clone, Copy, Debug)]
struct MochiSkeleton {
    root: BoneTransform,
    spine_lo: BoneTransform,
    spine_hi: BoneTransform,
    head: BoneTransform,
    ear_l: BoneTransform,
    ear_r: BoneTransform,
    ear_l_tip: [f32; 2],
    ear_r_tip: [f32; 2],
    tail_joints: [[f32; 2]; 5],
    paw_l: [f32; 2],
    paw_r: [f32; 2],
}

impl MochiSkeleton {
    fn from_rig(rig: &SmoothedRig) -> Self {
        let root_rest = [210.0, 258.0];
        let root = BoneTransform {
            rest: root_rest,
            pos: [root_rest[0] + rig.dx.val, root_rest[1] + rig.dy.val],
            rot: (rig.rot_deg.val * 0.24).to_radians(),
            sx: rig.scale_x.val,
            sy: rig.scale_y.val,
        };

        let slo_rest = [210.0, 228.0];
        let slo_base = root.skin(slo_rest);
        let spine_lo = BoneTransform {
            rest: slo_rest,
            pos: [slo_base[0] + rig.belly_dx.val, slo_base[1]],
            rot: root.rot + rig.spine_lo_rot.val.to_radians(),
            sx: root.sx,
            sy: root.sy,
        };

        let shi_rest = [210.0, 194.0];
        let spine_hi = BoneTransform {
            rest: shi_rest,
            pos: spine_lo.skin(shi_rest),
            rot: spine_lo.rot + rig.spine_hi_rot.val.to_radians(),
            sx: 1.0 + (rig.scale_x.val - 1.0) * 0.72,
            sy: 1.0 + (rig.scale_y.val - 1.0) * 0.72,
        };

        let head_rest = [208.0, 160.0];
        let head_base = spine_hi.skin(head_rest);
        let head = BoneTransform {
            rest: head_rest,
            pos: [head_base[0] + rig.head_dx.val, head_base[1] + rig.head_dy.val],
            rot: spine_hi.rot + rig.head_rot_deg.val.to_radians(),
            sx: 1.0 + (rig.scale_x.val - 1.0) * 0.35,
            sy: 1.0 + (rig.scale_y.val - 1.0) * 0.35,
        };

        let ear_l_rest = [152.0, 137.5];
        let ear_l = BoneTransform {
            rest: ear_l_rest,
            pos: head.skin(ear_l_rest),
            rot: head.rot + rig.ear_l.val.to_radians(),
            sx: head.sx,
            sy: head.sy,
        };

        let ear_r_rest = [248.0, 127.5];
        let ear_r = BoneTransform {
            rest: ear_r_rest,
            pos: head.skin(ear_r_rest),
            rot: head.rot + rig.ear_r.val.to_radians(),
            sx: head.sx,
            sy: head.sy,
        };

        let ear_l_tip = ear_l.skin([138.0, 111.0]);
        let ear_r_tip = ear_r.skin([255.0, 97.0]);

        // 4-bone hierarchical FK tail chain rooted on `SpineLower` at the lower-right hip.
        const REST_DEG: [f32; 4] = [-4.0, -32.0, -72.0, -96.0];
        const LENS: [f32; 4] = [19.0, 18.0, 17.0, 15.5];
        let mut tail_joints = [[0.0f32; 2]; 5];
        tail_joints[0] = spine_lo.skin([292.0, 246.0 + rig.tail_dy]);
        let hip_rot_deg = spine_lo.rot.to_degrees() * 0.55;
        let len_scale = (spine_lo.sx * 0.5 + spine_lo.sy * 0.5).clamp(0.85, 1.15);
        for i in 0..4 {
            let deg = (REST_DEG[i] + hip_rot_deg + rig.tail_ang[i].val).clamp(-142.0, 18.0);
            let (sa, ca) = deg.to_radians().sin_cos();
            let seg = LENS[i] * len_scale;
            tail_joints[i + 1] = [tail_joints[i][0] + ca * seg, tail_joints[i][1] + sa * seg];
        }

        let paw_l = spine_hi.skin([174.0 + rig.paw_l.0, 250.0 + rig.paw_l.1]);
        let paw_r = spine_hi.skin([246.0 + rig.paw_r.0, 248.0 + rig.paw_r.1]);

        Self {
            root,
            spine_lo,
            spine_hi,
            head,
            ear_l,
            ear_r,
            ear_l_tip,
            ear_r_tip,
            tail_joints,
            paw_l,
            paw_r,
        }
    }

    /// Smooth Linear Blend Skinning (LBS) for any rest vertex on Mochi's body contour or belly mesh.
    /// Partition-of-unity weights guarantee zero silhouette distortion at rest and organic S-curve flex in motion.
    fn skin_body_point(&self, p: [f32; 2]) -> [f32; 2] {
        let [x, y] = p;
        let u = ((260.0 - y) / 140.0).clamp(0.0, 1.0);
        let w_root = theme::smootherstep(1.0 - (u / 0.28).clamp(0.0, 1.0));
        let w_head_base = theme::smootherstep(((u - 0.56) / 0.34).clamp(0.0, 1.0));
        let rem = (1.0 - w_root - w_head_base).max(0.0);
        let t_mid = theme::smootherstep(((u - 0.16) / 0.52).clamp(0.0, 1.0));
        let mut w_slo = rem * (1.0 - t_mid);
        let mut w_shi = rem * t_mid;
        let mut w_head = w_head_base;

        // Localized smooth ear weights so outer ear cones articulate cleanly off the Head bone.
        let w_ear_l = if x < 174.0 && y < 152.0 {
            let wy = theme::smootherstep(((151.0 - y) / 34.0).clamp(0.0, 1.0));
            let wx = theme::smootherstep(((173.0 - x) / 26.0).clamp(0.0, 1.0));
            wy * wx
        } else {
            0.0
        };
        let w_ear_r = if x > 224.0 && y < 138.0 {
            let wy = theme::smootherstep(((137.0 - y) / 34.0).clamp(0.0, 1.0));
            let wx = theme::smootherstep(((x - 224.0) / 26.0).clamp(0.0, 1.0));
            wy * wx
        } else {
            0.0
        };

        let ear_sum = (w_ear_l + w_ear_r).min(1.0);
        let body_scale = 1.0 - ear_sum;
        let w_r = w_root * body_scale;
        w_slo *= body_scale;
        w_shi *= body_scale;
        w_head *= body_scale;

        let p_r = self.root.skin(p);
        let p_slo = self.spine_lo.skin(p);
        let p_shi = self.spine_hi.skin(p);
        let p_h = self.head.skin(p);
        let p_el = self.ear_l.skin(p);
        let p_er = self.ear_r.skin(p);

        [
            w_r * p_r[0] + w_slo * p_slo[0] + w_shi * p_shi[0] + w_head * p_h[0] + w_ear_l * p_el[0] + w_ear_r * p_er[0],
            w_r * p_r[1] + w_slo * p_slo[1] + w_shi * p_shi[1] + w_head * p_h[1] + w_ear_l * p_el[1] + w_ear_r * p_er[1],
        ]
    }

    #[inline]
    fn skin_inner_ear_l(&self, p: [f32; 2], tip_weight: f32) -> [f32; 2] {
        let a = self.head.skin(p);
        let b = self.ear_l.skin(p);
        [a[0] + (b[0] - a[0]) * tip_weight, a[1] + (b[1] - a[1]) * tip_weight]
    }

    #[inline]
    fn skin_inner_ear_r(&self, p: [f32; 2], tip_weight: f32) -> [f32; 2] {
        let a = self.head.skin(p);
        let b = self.ear_r.skin(p);
        [a[0] + (b[0] - a[0]) * tip_weight, a[1] + (b[1] - a[1]) * tip_weight]
    }
}

/// Build Mochi's plush curved club-tipped tail directly from the 5 FK tail bone joints:
/// sleeker at the hip (`R_BASE = 8.4`) swelling smoothly into a plump rounded tip (`R_TIP = 12.8`).
fn build_tail_geometry_from_joints(joints: &[[f32; 2]; 5]) -> TailGeometry {
    const R_BASE: f32 = 8.4;
    const R_TIP: f32 = 12.8;

    // Smooth quadratic B-spline subdivision across the 5 FK joints so the sitting curve stays silky.
    let mut center = Vec::with_capacity(18);
    let mid = |a: [f32; 2], b: [f32; 2]| [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
    let m01 = mid(joints[0], joints[1]);
    let m12 = mid(joints[1], joints[2]);
    let m23 = mid(joints[2], joints[3]);
    let m34 = mid(joints[3], joints[4]);
    center.push(joints[0]);
    center.push(m01);
    quad(m01, joints[1], m12, 4, &mut center);
    quad(m12, joints[2], m23, 4, &mut center);
    quad(m23, joints[3], m34, 4, &mut center);
    quad(m34, joints[4], joints[4], 2, &mut center);

    let m = center.len();
    let mut samples = Vec::with_capacity(m);
    let mut tip_dir = [0.0f32, -1.0f32];
    for k in 0..m {
        let prev = center[k.saturating_sub(1)];
        let next = center[(k + 1).min(m - 1)];
        let mut tx = next[0] - prev[0];
        let mut ty = next[1] - prev[1];
        let len = tx.hypot(ty).max(1e-4);
        tx /= len;
        ty /= len;
        if k + 1 == m {
            tip_dir = [tx, ty];
        }
        let u = k as f32 / (m - 1).max(1) as f32;
        // Smooth plush club swell toward the rounded tip (matches the black velvet cat reference).
        let swell = u * u * (3.0 - 2.0 * u);
        let r = R_BASE + (R_TIP - R_BASE) * swell;
        samples.push(TailSample { c: center[k], n: [-ty, tx], r });
    }

    // Continuous outer perimeter: left flank (base->tip) -> 10-step semicircular tip -> right flank (tip->base).
    let mut perimeter_svg = Vec::with_capacity(m * 2 + 10);
    for s in &samples {
        perimeter_svg.push([s.c[0] + s.n[0] * s.r, s.c[1] + s.n[1] * s.r]);
    }
    let last = samples[m - 1];
    let n_tip = [-tip_dir[1], tip_dir[0]];
    for j in 1..10 {
        let ang = std::f32::consts::FRAC_PI_2 - PI * (j as f32 / 10.0);
        let (sa, ca) = ang.sin_cos();
        perimeter_svg.push([
            last.c[0] + (tip_dir[0] * ca + n_tip[0] * sa) * last.r,
            last.c[1] + (tip_dir[1] * ca + n_tip[1] * sa) * last.r,
        ]);
    }
    for s in samples.iter().rev() {
        perimeter_svg.push([s.c[0] - s.n[0] * s.r, s.c[1] - s.n[1] * s.r]);
    }

    TailGeometry { samples, tip_dir, perimeter_svg }
}

/// 5-joint articulated sitting Cat Cursor tail tuned for Mochi's chubby loaf body.
#[allow(dead_code)]
fn build_tail_geometry(tail_ang: &[Spring1D; 4], tail_dy: f32) -> TailGeometry {
    const REST_DEG: [f32; 4] = [-4.0, -32.0, -72.0, -96.0];
    const LENS: [f32; 4] = [19.0, 18.0, 17.0, 15.5];
    let mut joints = [[0.0f32; 2]; 5];
    joints[0] = [292.0, 246.0 + tail_dy];
    for i in 0..4 {
        let deg = (REST_DEG[i] + tail_ang[i].val).clamp(-138.0, 14.0);
        let (sa, ca) = deg.to_radians().sin_cos();
        joints[i + 1] = [joints[i][0] + ca * LENS[i], joints[i][1] + sa * LENS[i]];
    }
    build_tail_geometry_from_joints(&joints)
}

/// Sample the 5-stop diagonal brand rim gradient (`x1=8%, y1=90% -> x2=92%, y2=12%` in 420x340).
fn sample_rim_grad(rim: &[Color32; 5], svg_x: f32, svg_y: f32) -> Color32 {
    let (x0, y0) = (420.0 * 0.08, 340.0 * 0.90);
    let (x1, y1) = (420.0 * 0.92, 340.0 * 0.12);
    let (dx, dy) = (x1 - x0, y1 - y0);
    let t = (((svg_x - x0) * dx + (svg_y - y0) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    const STOPS: [f32; 5] = [0.0, 0.28, 0.52, 0.76, 1.0];
    for i in 0..4 {
        if t <= STOPS[i + 1] {
            let local = ((t - STOPS[i]) / (STOPS[i + 1] - STOPS[i])).clamp(0.0, 1.0);
            return theme::lerp_color(rim[i], rim[i + 1], local);
        }
    }
    rim[4]
}

/// Evaluate soft 3-point backlit inner belly bleed inside the pitch-black `#04050C` body,
/// or rich breed-specific fur gradients (Tabby, Siamese colorpoints, Calico patches, Grey-White)
/// evaluated smoothly per vertex across Mochi's LBS-skinned GPU mesh.
fn sample_fur_body_color(skin: FurSkin, belly: &[Color32; 3], rim: &[Color32; 5], svg_x: f32, svg_y: f32) -> Color32 {
    let blend_radial = |base: &mut [f32; 3], cx: f32, cy: f32, rad: f32, target: Color32, peak: f32, power: f32| {
        let d = ((svg_x - cx).hypot(svg_y - cy) / rad).clamp(0.0, 1.0);
        if d < 1.0 {
            let fall = (1.0 - d).powf(power) * peak;
            base[0] += (target.r() as f32 - base[0]) * fall;
            base[1] += (target.g() as f32 - base[1]) * fall;
            base[2] += (target.b() as f32 - base[2]) * fall;
        }
    };
    let add_belly_neon = |base: &mut [f32; 3], scale: f32| {
        for &(cx, cy, rad, ci, cm, pa) in &[
            (152.0f32, 260.0f32, 74.0f32, belly[0], rim[0], 0.58f32 * scale),
            (212.0, 262.0, 62.0, belly[1], rim[3], 0.48 * scale),
            (268.0, 258.0, 72.0, belly[2], rim[4], 0.54 * scale),
        ] {
            let d = ((svg_x - cx).hypot(svg_y - cy) / rad).clamp(0.0, 1.0);
            if d < 1.0 {
                let col = if d < 0.48 { theme::lerp_color(ci, cm, d / 0.48) } else { cm };
                let fall = (1.0 - d) * (1.0 - d) * pa;
                base[0] += (col.r() as f32 - base[0]) * fall;
                base[1] += (col.g() as f32 - base[1]) * fall;
                base[2] += (col.b() as f32 - base[2]) * fall;
            }
        }
    };

    let v_t = ((svg_y - 106.0) / 154.0).clamp(0.0, 1.0);
    let rgb = match skin {
        FurSkin::Black => {
            let mut c = [4.0f32, 5.0, 12.0];
            add_belly_neon(&mut c, 1.0);
            c
        }
        FurSkin::Tuxedo => {
            let mut c = [10.0f32, 12.0, 20.0];
            add_belly_neon(&mut c, 0.55);
            c
        }
        FurSkin::OrangeTabby => {
            let top = hex(0xFFAE3E);
            let bot = hex(0xDD7016);
            let b = theme::lerp_color(top, bot, v_t * 0.88);
            let mut c = [b.r() as f32, b.g() as f32, b.b() as f32];
            // Soft warm highlight on crown + gentle backlit rim at base
            blend_radial(&mut c, 204.0, 152.0, 76.0, hex(0xFFC76B), 0.32, 1.6);
            add_belly_neon(&mut c, 0.14);
            c
        }
        FurSkin::SilverTabby => {
            let top = hex(0xB2BAC6);
            let bot = hex(0x6E7686);
            let b = theme::lerp_color(top, bot, v_t * 0.85);
            let mut c = [b.r() as f32, b.g() as f32, b.b() as f32];
            blend_radial(&mut c, 206.0, 156.0, 72.0, hex(0xCFD6E2), 0.28, 1.6);
            add_belly_neon(&mut c, 0.14);
            c
        }
        FurSkin::Siamese => {
            let top = hex(0xF5E7CE);
            let bot = hex(0xDFC7A2);
            let b = theme::lerp_color(top, bot, v_t * 0.78);
            let mut c = [b.r() as f32, b.g() as f32, b.b() as f32];
            // Iconic Siamese dark chocolate-brown colorpoints: ears & elliptical face mask!
            let choc = hex(0x4A3327);
            blend_radial(&mut c, 142.0, 118.0, 48.0, choc, 0.96, 1.35);
            blend_radial(&mut c, 253.0, 106.0, 50.0, choc, 0.96, 1.35);
            // Elliptical face mask centered around eyes/muzzle (`207, 160`)
            let md = (((svg_x - 207.0) / 70.0).hypot((svg_y - 161.0) / 38.0)).clamp(0.0, 1.0);
            if md < 1.0 {
                let mf = (1.0 - md).powf(1.25) * 0.92;
                c[0] += (choc.r() as f32 - c[0]) * mf;
                c[1] += (choc.g() as f32 - c[1]) * mf;
                c[2] += (choc.b() as f32 - c[2]) * mf;
            }
            add_belly_neon(&mut c, 0.10);
            c
        }
        FurSkin::Calico => {
            let top = hex(0xFCF9F3);
            let bot = hex(0xEAE1D5);
            let b = theme::lerp_color(top, bot, v_t * 0.72);
            let mut c = [b.r() as f32, b.g() as f32, b.b() as f32];
            // Smooth ear-cap base tinting (crisp organic patches painted on top in `paint_fur_markings`)
            blend_radial(&mut c, 144.0, 122.0, 46.0, hex(0xF08724), 0.96, 0.85);
            blend_radial(&mut c, 254.0, 110.0, 48.0, hex(0x3E2A22), 0.96, 0.85);
            blend_radial(&mut c, 128.0, 224.0, 38.0, hex(0xED8322), 0.92, 0.75);
            blend_radial(&mut c, 286.0, 206.0, 42.0, hex(0x3D2920), 0.92, 0.75);
            add_belly_neon(&mut c, 0.08);
            c
        }
        FurSkin::GreyWhite => {
            let top = hex(0x9FA7B5);
            let bot = hex(0x7C8494);
            let b = theme::lerp_color(top, bot, v_t * 0.72);
            let mut c = [b.r() as f32, b.g() as f32, b.b() as f32];
            add_belly_neon(&mut c, 0.12);
            c
        }
    };
    Color32::from_rgb(
        rgb[0].round().clamp(0.0, 255.0) as u8,
        rgb[1].round().clamp(0.0, 255.0) as u8,
        rgb[2].round().clamp(0.0, 255.0) as u8,
    )
}

/// Paint breed-specific skinned fur markings strictly inside Mochi's body contour (before inner ears & outer rim).
fn paint_fur_markings(
    painter: &egui::Painter,
    skin: FurSkin,
    to_body: &impl Fn(f32, f32) -> Pos2,
    to_head: &impl Fn(f32, f32) -> Pos2,
    sc: f32,
) {
    let paint_curved_stripe = |pts_svg: &[[f32; 2]], col: Color32, width: f32, use_head: bool| {
        let scr: Vec<Pos2> = pts_svg
            .iter()
            .map(|&[x, y]| if use_head { to_head(x, y) } else { to_body(x, y) })
            .collect();
        painter.add(egui::Shape::line(scr, Stroke::new((width * sc).max(1.2), col)));
    };

    let paint_bib = |cx: f32, top_y: f32, half_w: f32, col: Color32| {
        let mut pts = Vec::with_capacity(18);
        for i in 0..=14 {
            let u = i as f32 / 14.0;
            let ang = PI + PI * u;
            let x = cx + ang.cos() * half_w;
            let y = 257.0 + ang.sin() * (257.0 - top_y);
            pts.push(to_body(x, y));
        }
        painter.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
    };

    match skin {
        FurSkin::Black => {}
        FurSkin::Tuxedo => {
            // Plump snowy-white tuxedo chest V-bib + two little white front mittens resting on the floor line!
            paint_bib(210.0, 198.0, 40.0, hex(0xF5F7FC));
            paint_ellipse_filled(painter, to_body(166.0, 253.0), 13.5 * sc, 6.2 * sc, hex(0xF5F7FC));
            paint_ellipse_filled(painter, to_body(252.0, 253.0), 13.5 * sc, 6.2 * sc, hex(0xF5F7FC));
        }
        FurSkin::OrangeTabby | FurSkin::SilverTabby => {
            let (stripe_col, bib_col, paw_col) = if skin == FurSkin::OrangeTabby {
                (hex(0xB5470E), hex(0xFFF3E2), hex(0xFFF6EA))
            } else {
                (hex(0x363C4A), hex(0xF2F5FA), hex(0xF4F6FA))
            };
            // Soft lighter chest bib & cute front paws
            paint_bib(210.0, 206.0, 38.0, theme::with_alpha(bib_col, 0.88));
            paint_ellipse_filled(painter, to_body(164.0, 253.0), 12.5 * sc, 5.8 * sc, paw_col);
            paint_ellipse_filled(painter, to_body(254.0, 253.0), 12.5 * sc, 5.8 * sc, paw_col);

            // Classic tabby forehead `M` (3 crisp vertical strokes between ears)
            paint_curved_stripe(&[[191.0, 122.0], [193.0, 130.0], [195.0, 138.0]], stripe_col, 4.4, true);
            paint_curved_stripe(&[[205.0, 119.0], [205.5, 129.0], [206.0, 141.0]], stripe_col, 4.8, true);
            paint_curved_stripe(&[[219.0, 121.0], [217.5, 129.0], [216.0, 137.0]], stripe_col, 4.4, true);

            // 3 curved tiger flank stripes on left & right sides (strictly inside body_svg!)
            for (y0, x_out, x_in) in [(194.0f32, 118.0f32, 146.0f32), (213.0, 115.0, 149.0), (232.0, 120.0, 148.0)] {
                let mut pts = vec![[x_out, y0]];
                quad([x_out, y0], [(x_out + x_in) * 0.5, y0 - 3.5], [x_in, y0 + 2.5], 6, &mut pts);
                paint_curved_stripe(&pts, stripe_col, 5.2, false);
            }
            for (y0, x_out, x_in) in [(186.0f32, 297.0f32, 269.0f32), (206.0, 304.0, 270.0), (226.0, 303.0, 272.0)] {
                let mut pts = vec![[x_out, y0]];
                quad([x_out, y0], [(x_out + x_in) * 0.5, y0 - 3.5], [x_in, y0 + 2.5], 6, &mut pts);
                paint_curved_stripe(&pts, stripe_col, 5.2, false);
            }
        }
        FurSkin::Siamese => {
            // Soft chocolate-brown Siamese paws resting on the floor line
            let choc = hex(0x463024);
            paint_ellipse_filled(painter, to_body(166.0, 253.0), 13.0 * sc, 6.0 * sc, choc);
            paint_ellipse_filled(painter, to_body(252.0, 253.0), 13.0 * sc, 6.0 * sc, choc);
        }
        FurSkin::Calico => {
            // Soft organic asymmetric calico flank spots strictly inside the body silhouette
            paint_ellipse_filled(painter, to_body(142.0, 224.0), 18.0 * sc, 15.0 * sc, hex(0xEE8422));
            paint_ellipse_filled(painter, to_body(276.0, 208.0), 19.0 * sc, 16.0 * sc, hex(0x3D2920));
            paint_ellipse_filled(painter, to_body(258.0, 238.0), 13.0 * sc, 10.5 * sc, hex(0xF08926));
            paint_ellipse_filled(painter, to_body(154.0, 244.0), 10.0 * sc, 8.0 * sc, hex(0x3F2A22));
        }
        FurSkin::GreyWhite => {
            // Plush British Shorthair snowy-white cheeks/muzzle + wide rounded chest bib + white paws!
            paint_bib(210.0, 184.0, 56.0, hex(0xF6F8FC));
            paint_ellipse_filled(painter, to_head(184.0, 180.0), 22.0 * sc, 15.5 * sc, hex(0xF6F8FC));
            paint_ellipse_filled(painter, to_head(234.0, 174.0), 22.0 * sc, 15.5 * sc, hex(0xF6F8FC));
            paint_ellipse_filled(painter, to_body(164.0, 253.0), 13.5 * sc, 6.2 * sc, hex(0xF6F8FC));
            paint_ellipse_filled(painter, to_body(254.0, 253.0), 13.5 * sc, 6.2 * sc, hex(0xF6F8FC));
        }
    }
}

// ================================================================== Single-Motion Rig Pose

#[derive(Clone, Copy)]
struct RigPose {
    scale_x: f32,
    scale_y: f32,
    dy: f32,
    dx: f32,
    rot_deg: f32,
    head_dx: f32,
    head_dy: f32,
    head_rot_deg: f32,
    ear_l_deg: f32,
    ear_r_deg: f32,
    tail_base_deg: f32,
    tail_wave_amp: f32,
    tail_wave_phase: f32,
    tail_curl_deg: f32,
    tail_dy: f32,
    eyes: Eyes,
    mouth: Mouth,
    blush: bool,
    paw_l: Option<(f32, f32, f32)>, // (dx, dy, scale_y)
    paw_r: Option<(f32, f32, f32)>,
    paw_wash: Option<(f32, f32)>,
    headphones: bool,
    sonic_phase: Option<f32>,
    vinyl_deck: bool,
    disco_phase: Option<f32>,
    karaoke_phase: Option<f32>,
    sleep_bubble: Option<f32>,
    loading_shimmer: Option<f32>,
    bass_ring: Option<f32>,
    fx_ear_arcs: Option<f32>,
    fx_grumpy: Option<f32>,
    fx_startled: Option<f32>,
    puff_amt: f32,
    fx_lightstick: Option<f32>,
    fx_push_cup: Option<f32>,
    fx_cardboard_box: Option<f32>,
    fx_yarn_ball: Option<f32>,
    fx_toilet_paper: Option<f32>,
    fx_waterfall_cry: Option<f32>,
    fx_eat_pizza: Option<f32>,
    fx_christmas_tree: Option<f32>,
    fx_cozy_scarf: Option<f32>,
    fx_hold_knife: Option<f32>,
    fx_rain_umbrella: Option<f32>,
    fx_confused: Option<f32>,
    fx_low_battery: Option<f32>,
    fx_soul_burn: Option<f32>,
    fx_sick_blanket: Option<f32>,
    fx_bubble_bath: Option<f32>,
    fx_toilet_time: Option<f32>,
    fx_fishbowl: Option<f32>,
    fx_play_guitar: Option<f32>,
    fx_play_piano: Option<f32>,
    fx_play_drums: Option<f32>,
    fx_play_trumpet: Option<f32>,
}

fn compute_pose(st: &MascotState, now: f64) -> RigPose {
    let spec = mood_spec(st.mood);
    let bp = st.beat_phase;
    let t = now as f32;
    let mut pose = RigPose {
        scale_x: 1.0,
        scale_y: 1.0,
        dy: 0.0,
        dx: 0.0,
        rot_deg: 0.0,
        head_dx: 0.0,
        head_dy: 0.0,
        head_rot_deg: 0.0,
        ear_l_deg: 0.0,
        ear_r_deg: 0.0,
        tail_base_deg: 0.0,
        tail_wave_amp: 9.5,
        tail_wave_phase: t * 1.9,
        tail_curl_deg: -4.0,
        tail_dy: 0.0,
        eyes: spec.eyes,
        mouth: spec.mouth,
        blush: spec.blush,
        paw_l: None,
        paw_r: None,
        paw_wash: None,
        headphones: false,
        sonic_phase: None,
        vinyl_deck: false,
        disco_phase: None,
        karaoke_phase: None,
        sleep_bubble: None,
        loading_shimmer: None,
        bass_ring: None,
        fx_ear_arcs: None,
        fx_grumpy: None,
        fx_startled: None,
        puff_amt: 0.0,
        fx_lightstick: None,
        fx_push_cup: None,
        fx_cardboard_box: None,
        fx_yarn_ball: None,
        fx_toilet_paper: None,
        fx_waterfall_cry: None,
        fx_eat_pizza: None,
        fx_christmas_tree: None,
        fx_cozy_scarf: None,
        fx_hold_knife: None,
        fx_rain_umbrella: None,
        fx_confused: None,
        fx_low_battery: None,
        fx_soul_burn: None,
        fx_sick_blanket: None,
        fx_bubble_bath: None,
        fx_toilet_time: None,
        fx_fishbowl: None,
        fx_play_guitar: None,
        fx_play_piano: None,
        fx_play_drums: None,
        fx_play_trumpet: None,
    };

    // Exclusive Cute Action (strict Single-Motion: overrides base mood completely)
    if let Some((act, started)) = st.active_action {
        let elapsed = (now - started).max(0.0) as f32;
        let dur = action_duration(act) as f32;
        let p = (elapsed / dur).clamp(0.0, 1.0);
        // Smooth C2 fade-in / fade-out envelope so cyclic actions never snap on start or end.
        let env_io = theme::smootherstep((p / 0.14).min(1.0)) * theme::smootherstep(((1.0 - p) / 0.16).min(1.0));
        match act {
            CuteAction::Pet => {
                pose.eyes = Eyes::Love;
                pose.mouth = Mouth::Open;
                pose.blush = true;
                if p < 0.28 {
                    let k = theme::smootherstep(p / 0.28);
                    pose.scale_x = 1.0 + 0.13 * k;
                    pose.scale_y = 1.0 - 0.14 * k;
                    pose.dy = 4.0 * k;
                    pose.head_dy = 3.5 * k;
                    pose.ear_l_deg = -15.0 * k;
                    pose.ear_r_deg = 15.0 * k;
                } else if p < 0.60 {
                    let k = theme::smootherstep((p - 0.28) / 0.32);
                    pose.scale_x = 1.13 - 0.18 * k;
                    pose.scale_y = 0.86 + 0.21 * k;
                    pose.dy = 4.0 - 12.0 * k;
                    pose.head_dy = 3.5 - 6.5 * k;
                    pose.ear_l_deg = -15.0 + 20.0 * k;
                    pose.ear_r_deg = 15.0 - 20.0 * k;
                } else {
                    let k = theme::smootherstep((p - 0.60) / 0.40);
                    pose.scale_x = 0.95 + 0.05 * k;
                    pose.scale_y = 1.07 - 0.07 * k;
                    pose.dy = -8.0 * (1.0 - k);
                    pose.ear_l_deg = 5.0 * (1.0 - k);
                    pose.ear_r_deg = -5.0 * (1.0 - k);
                }
                pose.tail_base_deg = -10.0 * env_io;
                pose.tail_wave_amp = 22.0 * env_io + 6.0;
                pose.tail_wave_phase = (elapsed / 0.32) * TAU;
                pose.tail_curl_deg = 14.0;
            }
            CuteAction::Knead => {
                pose.eyes = Eyes::Love;
                pose.mouth = Mouth::W;
                pose.blush = true;
                let cyc = (elapsed / 1.1) * TAU;
                pose.scale_x = 1.0 + 0.03 * env_io;
                pose.scale_y = 1.0 - 0.03 * env_io;
                pose.rot_deg = 1.8 * cyc.cos() * env_io;
                pose.head_rot_deg = -2.8 * cyc.cos() * env_io;
                pose.dy = 1.0 * env_io;
                pose.ear_l_deg = (-8.0 + 4.0 * cyc.sin()) * env_io;
                pose.ear_r_deg = (8.0 - 4.0 * cyc.sin()) * env_io;
                let l = cyc.sin();
                let r = (cyc + PI).sin();
                pose.paw_l = Some((0.0, (-7.0 * l.max(0.0) + 3.0 * (-l).max(0.0)) * env_io, 1.0 - 0.1 * (-l).max(0.0) * env_io));
                pose.paw_r = Some((0.0, (-7.0 * r.max(0.0) + 3.0 * (-r).max(0.0)) * env_io, 1.0 - 0.1 * (-r).max(0.0) * env_io));
                pose.tail_wave_amp = 15.0;
                pose.tail_wave_phase = cyc;
                pose.tail_curl_deg = 12.0;
            }
            CuteAction::Wash => {
                pose.eyes = Eyes::Chill;
                pose.mouth = Mouth::W;
                pose.blush = true;
                let cyc = (elapsed / 1.3) * TAU;
                pose.rot_deg = (-0.5 + 2.5 * cyc.cos()) * env_io;
                pose.head_rot_deg = (-4.5 + 3.5 * cyc.sin()) * env_io;
                pose.ear_l_deg = (-16.0 - 5.0 * cyc.cos()) * env_io;
                pose.ear_r_deg = (6.0 + 4.0 * cyc.sin()) * env_io;
                let w = (elapsed / 0.85) * TAU;
                pose.paw_wash = Some((w.cos() * 7.0 - 2.0, w.sin() * 8.0 - 8.0));
                pose.tail_wave_amp = 9.0;
                pose.tail_wave_phase = elapsed * 2.2;
            }
            CuteAction::Stretch => {
                // Authentic Cat Cursor stretch: bow low, extend paws, fold ears pleasantly, curl tail high!
                pose.eyes = Eyes::Love;
                pose.mouth = Mouth::W;
                pose.blush = false;
                if p < 0.24 {
                    let k = theme::smootherstep(p / 0.24);
                    pose.scale_x = 1.0 + 0.18 * k;
                    pose.scale_y = 1.0 - 0.16 * k;
                    pose.dy = 5.5 * k;
                    pose.head_dy = 7.0 * k;
                    pose.head_rot_deg = -6.0 * k;
                    pose.ear_l_deg = -18.0 * k;
                    pose.ear_r_deg = 18.0 * k;
                } else if p < 0.58 {
                    let k = theme::smootherstep((p - 0.24) / 0.34);
                    pose.scale_x = 1.18 - 0.28 * k;
                    pose.scale_y = 0.84 + 0.34 * k;
                    pose.dy = 5.5 - 19.0 * k;
                    pose.head_dy = 7.0 - 13.0 * k;
                    pose.head_rot_deg = -6.0 + 10.0 * k;
                    pose.ear_l_deg = -18.0 + 6.0 * k;
                    pose.ear_r_deg = 18.0 - 6.0 * k;
                } else {
                    let k = theme::smootherstep((p - 0.58) / 0.42);
                    pose.scale_x = 0.90 + 0.10 * k;
                    pose.scale_y = 1.18 - 0.18 * k;
                    pose.dy = -13.5 * (1.0 - k);
                    pose.head_dy = -6.0 * (1.0 - k);
                    pose.head_rot_deg = 4.0 * (1.0 - k);
                    pose.ear_l_deg = -12.0 * (1.0 - k);
                    pose.ear_r_deg = 12.0 * (1.0 - k);
                }
                let arc = (p * PI).sin();
                pose.tail_base_deg = -14.0 * arc;
                pose.tail_curl_deg = -14.0 * arc - 3.0;
                pose.tail_wave_amp = 6.0;
                pose.paw_l = Some((-14.0 * env_io, 4.0 * env_io, 0.86));
                pose.paw_r = Some((14.0 * env_io, 4.0 * env_io, 0.86));
            }
            CuteAction::EarTwitch => {
                // Authentic Cat Cursor staggered left-then-right brisk ear flick!
                pose.eyes = Eyes::Glance;
                pose.mouth = Mouth::W;
                pose.blush = false;
                pose.rot_deg = -(p * TAU * 1.5).sin() * 2.2 * (1.0 - p);
                pose.head_rot_deg = (p * PI).sin() * 5.0;
                let flick_l = if (0.05..0.48).contains(&p) {
                    -((p - 0.05) / 0.43 * TAU).sin() * 26.0
                } else {
                    0.0
                };
                let flick_r = if (0.28..0.82).contains(&p) {
                    ((p - 0.28) / 0.54 * TAU).sin() * 28.0
                } else {
                    0.0
                };
                pose.ear_l_deg = flick_l;
                pose.ear_r_deg = flick_r;
                pose.tail_wave_amp = 14.0;
                pose.tail_wave_phase = elapsed * 5.0;
                pose.fx_ear_arcs = Some((elapsed / 0.48).fract());
            }
            CuteAction::Grumpy => {
                pose.eyes = Eyes::Grumpy;
                pose.mouth = Mouth::Grumpy;
                pose.blush = false;
                let env = (p * PI).sin();
                pose.scale_x = 1.0 + 0.08 * env;
                pose.scale_y = 1.0 - 0.09 * env;
                pose.rot_deg = -4.5 * env;
                pose.head_rot_deg = -4.0 * env;
                pose.dy = 3.5 * env;
                // Grumpy flattened airplane ears + fast irritated tail thump!
                pose.ear_l_deg = -25.0 * env;
                pose.ear_r_deg = 25.0 * env;
                pose.tail_base_deg = 12.0 * env;
                pose.tail_wave_amp = 24.0 * env + 6.0;
                pose.tail_wave_phase = elapsed * 9.5;
                pose.fx_grumpy = Some((elapsed / 0.55).fract());
            }
            CuteAction::Pounce => {
                pose.eyes = Eyes::Pounce;
                pose.mouth = Mouth::W;
                pose.blush = false;
                pose.tail_wave_amp = 24.0 * env_io + 6.0;
                pose.tail_wave_phase = (elapsed / 0.22) * TAU;
                pose.tail_curl_deg = 16.0;
                if p < 0.54 {
                    let crouch = theme::smootherstep((p / 0.18).min(1.0));
                    pose.scale_x = 1.0 + 0.15 * crouch;
                    pose.scale_y = 1.0 - 0.20 * crouch;
                    pose.dy = 8.0 * crouch;
                    pose.head_dy = 6.0 * crouch;
                    pose.rot_deg = ((p / 0.14) * TAU).sin() * 3.0 * crouch;
                    pose.ear_l_deg = 11.0 * crouch;
                    pose.ear_r_deg = -11.0 * crouch;
                } else if p < 0.76 {
                    let u = (p - 0.54) / 0.22;
                    let k = (u * PI).sin();
                    pose.scale_x = 1.0 - 0.10 * k;
                    pose.scale_y = 1.0 + 0.16 * k;
                    pose.dy = -24.0 * k;
                    pose.head_dy = -6.0 * k;
                    pose.ear_l_deg = -14.0 * k;
                    pose.ear_r_deg = 14.0 * k;
                } else {
                    let k = theme::smootherstep((p - 0.76) / 0.24);
                    let land = (1.0 - k) * (k * PI).sin().max(0.0);
                    pose.scale_x = 1.0 + 0.08 * (1.0 - k);
                    pose.scale_y = 1.0 - 0.08 * (1.0 - k);
                    pose.dy = 2.5 * (1.0 - k) + land;
                }
            }
            CuteAction::Starstruck => {
                pose.eyes = Eyes::Starstruck;
                pose.mouth = Mouth::Open;
                pose.blush = true;
                let b = (0.5 - 0.5 * (p * TAU * 4.0).cos()) * env_io;
                pose.scale_x = 1.0 - 0.06 * b;
                pose.scale_y = 1.0 + 0.09 * b;
                pose.dy = -11.0 * b;
                pose.rot_deg = (p * TAU * 2.0).sin() * 2.0 * env_io;
                pose.ear_l_deg = 8.0 * b;
                pose.ear_r_deg = -8.0 * b;
                pose.tail_base_deg = -14.0 * env_io;
                pose.tail_wave_amp = 22.0 * env_io + 6.0;
                pose.tail_wave_phase = (elapsed / 0.26) * TAU;
            }
            CuteAction::LeftPaw => {
                pose.eyes = Eyes::Round;
                pose.mouth = Mouth::W;
                pose.blush = false;
                let bat = (p * TAU * 2.0).sin().max(0.0) * env_io;
                pose.rot_deg = -4.0 * bat;
                pose.head_rot_deg = -5.5 * env_io;
                pose.ear_l_deg = 9.0 * env_io;
                pose.ear_r_deg = -5.0 * env_io;
                pose.paw_l = Some((-14.0 - 10.0 * bat, -16.0 - 18.0 * bat, 1.0 + 0.12 * bat));
                pose.tail_wave_amp = 16.0;
                pose.tail_wave_phase = elapsed * 5.5;
            }
            CuteAction::RightPaw => {
                pose.eyes = Eyes::Round;
                pose.mouth = Mouth::W;
                pose.blush = false;
                let bat = (p * TAU * 2.0).sin().max(0.0) * env_io;
                pose.rot_deg = 4.0 * bat;
                pose.head_rot_deg = 5.5 * env_io;
                pose.ear_l_deg = 5.0 * env_io;
                pose.ear_r_deg = -9.0 * env_io;
                pose.paw_r = Some((14.0 + 10.0 * bat, -16.0 - 18.0 * bat, 1.0 + 0.12 * bat));
                pose.tail_wave_amp = 16.0;
                pose.tail_wave_phase = elapsed * 5.5;
            }
            CuteAction::BothPaws => {
                pose.eyes = Eyes::Love;
                pose.mouth = Mouth::Open;
                pose.blush = true;
                let l_up = (0.5 - 0.5 * (p * TAU * 3.0).cos()) * env_io;
                let r_up = (0.5 - 0.5 * (p * TAU * 3.0 + PI).cos()) * env_io;
                pose.scale_x = 1.0 - 0.04 * (l_up + r_up) * 0.5;
                pose.scale_y = 1.0 + 0.06 * (l_up + r_up) * 0.5;
                pose.dy = -6.0 * (l_up + r_up) * 0.5;
                pose.rot_deg = 3.5 * (l_up - r_up);
                pose.ear_l_deg = 7.0 * l_up;
                pose.ear_r_deg = -7.0 * r_up;
                pose.paw_l = Some((-12.0 - 6.0 * l_up, -14.0 - 18.0 * l_up, 0.95 + 0.12 * l_up));
                pose.paw_r = Some((12.0 + 6.0 * r_up, -14.0 - 18.0 * r_up, 0.95 + 0.12 * r_up));
                pose.tail_base_deg = -10.0 * env_io;
                pose.tail_wave_amp = 20.0;
                pose.tail_wave_phase = elapsed * 6.5;
            }
            CuteAction::SparkleEyes => {
                // Ultra-cute pleading giant sparkling eyes: adorable head tilt, perked ears, rosy blush,
                // cozy tucked paws gently bobbing, and happy swishing club-tip tail!
                pose.eyes = Eyes::SparkleBig;
                pose.mouth = Mouth::W;
                pose.blush = true;
                let bob = (0.5 - 0.5 * (elapsed / 0.85 * TAU).cos()) * env_io;
                pose.scale_x = 1.0 - 0.025 * bob;
                pose.scale_y = 1.0 + 0.038 * bob;
                pose.dy = -3.0 * bob;
                pose.rot_deg = -2.2 * env_io;
                pose.head_rot_deg = (-7.5 + 1.8 * (elapsed * 3.0).sin()) * env_io;
                pose.head_dy = (-1.8 - 1.5 * bob) * env_io;
                pose.ear_l_deg = (8.0 + 3.0 * bob) * env_io;
                pose.ear_r_deg = (-7.0 - 3.0 * bob) * env_io;
                pose.paw_l = Some((-4.0, -8.0 - 4.0 * bob, 0.92));
                pose.paw_r = Some((4.0, -8.0 - 4.0 * bob, 0.92));
                pose.tail_base_deg = -6.0 * env_io;
                pose.tail_wave_amp = 16.0;
                pose.tail_wave_phase = elapsed * 4.4;
                pose.tail_curl_deg = -6.0;
            }
            CuteAction::Lightstick => {
                // Image 2: Holding TWO glowing neon pink lightsticks and cheering rhythmically!
                pose.eyes = Eyes::Round;
                pose.mouth = Mouth::Open;
                pose.blush = true;
                let cyc = (elapsed / 0.42) * TAU;
                let bounce = 0.5 - 0.5 * (cyc * 2.0).cos();
                pose.scale_x = 1.0 + (0.04 - 0.08 * bounce) * env_io;
                pose.scale_y = 1.0 + (-0.04 + 0.09 * bounce) * env_io;
                pose.dy = -9.0 * bounce * env_io;
                pose.rot_deg = 4.5 * cyc.sin() * env_io;
                pose.head_rot_deg = 3.5 * cyc.cos() * env_io;
                pose.ear_l_deg = (6.0 + 7.0 * bounce) * env_io;
                pose.ear_r_deg = (-6.0 - 7.0 * bounce) * env_io;
                pose.tail_base_deg = -8.0 * env_io;
                pose.tail_wave_amp = 22.0;
                pose.tail_wave_phase = cyc * 1.4;
                pose.fx_lightstick = Some(elapsed);
            }
            CuteAction::PushCup => {
                // Image 3: Naughty cat stares dead-eyed, rhythmically nudges the coffee cup 3 times before shoving it off!
                pose.mouth = Mouth::W;
                pose.blush = false;
                if p < 0.14 {
                    // Beat 0: Lock-on side-eye at the cup, paw poised to poke.
                    let k = theme::smootherstep(p / 0.14);
                    pose.eyes = Eyes::Glance;
                    pose.rot_deg = 2.5 * k;
                    pose.head_rot_deg = 4.0 * k;
                    pose.ear_l_deg = 5.0 * k;
                    pose.ear_r_deg = -5.0 * k;
                    pose.paw_r = Some((26.0 + 10.0 * k, -14.0 * k, 0.92));
                    pose.tail_wave_amp = 10.0;
                } else if p < 0.34 {
                    // Beat 1: Nudge #1 (*tap!*) then slight retract to watch it wobble.
                    let u = (p - 0.14) / 0.20;
                    let (paw_dx, paw_dy, lean) = if u < 0.36 {
                        let f = theme::smootherstep(u / 0.36);
                        (36.0 + 22.0 * f, -14.0 - 4.0 * (f * PI).sin(), f)
                    } else {
                        let r = theme::smootherstep((u - 0.36) / 0.64);
                        (58.0 - 14.0 * r, -14.0, 1.0 - 0.5 * r)
                    };
                    pose.eyes = Eyes::Glance;
                    pose.rot_deg = 2.5 + 2.8 * lean;
                    pose.dx = 2.5 * lean;
                    pose.head_rot_deg = 4.0 + 1.5 * lean;
                    pose.ear_l_deg = 5.0 + 2.0 * lean;
                    pose.ear_r_deg = -5.0 - 2.0 * lean;
                    pose.paw_r = Some((paw_dx, paw_dy, 0.92));
                    pose.tail_wave_amp = 13.0;
                } else if p < 0.54 {
                    // Beat 2: Nudge #2 (*tap-tap!*) onto the perilous brink, pause for suspense.
                    let u = (p - 0.34) / 0.20;
                    let (paw_dx, paw_dy, lean) = if u < 0.36 {
                        let f = theme::smootherstep(u / 0.36);
                        (44.0 + 30.0 * f, -14.0 - 5.0 * (f * PI).sin(), f)
                    } else {
                        let r = theme::smootherstep((u - 0.36) / 0.64);
                        (74.0 - 18.0 * r, -15.0, 1.0 - 0.35 * r)
                    };
                    pose.eyes = Eyes::Glance;
                    pose.rot_deg = 3.9 + 3.4 * lean;
                    pose.dx = 1.25 + 3.75 * lean;
                    pose.head_rot_deg = 4.75 + 2.0 * lean;
                    pose.ear_l_deg = 6.0 + 2.0 * lean;
                    pose.ear_r_deg = -6.0 - 2.0 * lean;
                    pose.paw_r = Some((paw_dx, paw_dy, 0.92));
                    pose.tail_wave_amp = 16.0;
                } else if p < 0.64 {
                    // Beat 3: Quick wind-up + decisive final shove (*BOOP!*) over the ledge!
                    let u = (p - 0.54) / 0.10;
                    let (paw_dx, paw_dy, rot, dx, head_rot) = if u < 0.25 {
                        let w = theme::smootherstep(u / 0.25);
                        (56.0 - 10.0 * w, -15.0 + 2.0 * w, 6.1 - 1.5 * w, 3.7 - 0.9 * w, 6.0 - 0.8 * w)
                    } else {
                        let f = theme::smootherstep((u - 0.25) / 0.75);
                        (46.0 + 48.0 * f, -13.0 - 8.0 * (f * PI).sin(), 4.6 + 5.4 * f, 2.8 + 5.7 * f, 5.2 + 4.3 * f)
                    };
                    pose.eyes = Eyes::Glance;
                    pose.rot_deg = rot;
                    pose.dx = dx;
                    pose.head_rot_deg = head_rot;
                    pose.ear_l_deg = 8.0;
                    pose.ear_r_deg = -8.0;
                    pose.paw_r = Some((paw_dx, paw_dy, 0.94));
                    pose.tail_wave_amp = 20.0;
                } else if p < 0.74 {
                    // Peek over the edge watching the cup plummet under gravity.
                    let u = theme::smootherstep((p - 0.64) / 0.10);
                    pose.eyes = Eyes::Glance;
                    pose.rot_deg = 10.0 - 1.5 * u;
                    pose.dx = 8.5 - 1.7 * u;
                    pose.head_rot_deg = 9.5 + 2.0 * u;
                    pose.ear_l_deg = 7.0;
                    pose.ear_r_deg = -7.0;
                    pose.paw_r = Some((94.0 - 38.0 * u, -15.0, 0.92));
                    pose.tail_wave_amp = 15.0;
                } else {
                    // Innocent aftermath: wide round eyes + cheeky head tilt ("Wasn't me~").
                    let k = theme::smootherstep((p - 0.74) / 0.26);
                    pose.eyes = Eyes::Round;
                    pose.rot_deg = 8.5 * (1.0 - k);
                    pose.dx = 6.8 * (1.0 - k);
                    pose.head_rot_deg = 11.5 * (1.0 - k) - 4.5 * (k * PI).sin();
                    pose.ear_l_deg = 7.0 * (1.0 - k);
                    pose.ear_r_deg = -7.0 * (1.0 - k);
                    if p < 0.82 {
                        let back = 1.0 - (p - 0.74) / 0.08;
                        pose.paw_r = Some((26.0 + 30.0 * back, -15.0 * back, 0.92));
                    }
                    pose.tail_wave_amp = 12.0;
                }
                pose.fx_push_cup = Some(p);
            }
            CuteAction::PuffUp => {
                // Image 4: Startled spiky puffed-up furball (soot-sprite style)!
                pose.eyes = Eyes::Startled;
                pose.mouth = Mouth::SingO;
                pose.blush = false;
                let puff = if p < 0.18 {
                    theme::smootherstep(p / 0.18)
                } else if p < 0.78 {
                    1.0
                } else {
                    1.0 - theme::smootherstep((p - 0.78) / 0.22)
                };
                let shiv = (elapsed * 34.0).sin() * puff;
                let hop = if p < 0.34 { (p / 0.34 * PI).sin() } else { 0.0 };
                pose.puff_amt = puff;
                pose.scale_x = 1.0 + 0.10 * puff - 0.06 * hop;
                pose.scale_y = 1.0 + 0.08 * puff + 0.14 * hop;
                pose.dx = 1.6 * shiv;
                pose.dy = -20.0 * hop;
                pose.ear_l_deg = 14.0 * puff;
                pose.ear_r_deg = -14.0 * puff;
                pose.tail_base_deg = -26.0 * puff;
                pose.tail_wave_amp = 8.0 * puff;
                pose.tail_wave_phase = elapsed * 18.0;
                pose.fx_startled = Some((p * 1.4).min(1.0));
            }
            CuteAction::HeartEyes => {
                // Image 5: Adorable wide golden-rimmed eyes with big crisp white HEARTS inside + awe "O" mouth!
                pose.eyes = Eyes::HeartSparkle;
                pose.mouth = Mouth::KaraokeO;
                pose.blush = true;
                let b = (0.5 - 0.5 * (elapsed / 0.65 * TAU).cos()) * env_io;
                pose.scale_x = 1.0 - 0.04 * b;
                pose.scale_y = 1.0 + 0.06 * b;
                pose.dy = -6.5 * b;
                pose.rot_deg = 2.4 * (elapsed * 3.4).sin() * env_io;
                pose.head_rot_deg = -3.8 * (elapsed * 2.2).cos() * env_io;
                pose.ear_l_deg = (9.0 + 4.0 * b) * env_io;
                pose.ear_r_deg = (-9.0 - 4.0 * b) * env_io;
                pose.tail_base_deg = -10.0 * env_io;
                pose.tail_wave_amp = 18.0;
                pose.tail_wave_phase = elapsed * 5.2;
            }
            CuteAction::CardboardBox => {
                // Image 7: Cozy cat ducking into a kraft cardboard box with ears & huge eyes peeking out!
                pose.eyes = Eyes::SparkleBig;
                pose.mouth = Mouth::W;
                pose.blush = false;
                let duck = if p < 0.22 {
                    theme::smootherstep(p / 0.22)
                } else if p < 0.80 {
                    1.0
                } else {
                    1.0 - theme::smootherstep((p - 0.80) / 0.20)
                };
                let peek = ((elapsed * 2.4).sin() * 0.5 + 0.5) * duck;
                pose.dy = 26.0 * duck - 6.0 * peek;
                pose.head_dy = 4.0 * duck - 4.0 * peek;
                pose.head_rot_deg = (elapsed * 1.9).sin() * 5.0 * duck;
                pose.ear_l_deg = (8.0 + 4.0 * peek) * duck;
                pose.ear_r_deg = (-8.0 - 4.0 * peek) * duck;
                pose.tail_wave_amp = 4.0;
                pose.fx_cardboard_box = Some(p);
            }
            CuteAction::YarnBall => {
                // Image 8: Playful tilted rolling kitten hugging & batting a bright orange yarn ball!
                pose.eyes = Eyes::SparkleBig;
                pose.mouth = Mouth::W;
                pose.blush = true;
                let tilt_env = if p < 0.18 {
                    theme::smootherstep(p / 0.18)
                } else if p < 0.82 {
                    1.0
                } else {
                    1.0 - theme::smootherstep((p - 0.82) / 0.18)
                };
                let rock = (elapsed * 4.8).sin();
                pose.rot_deg = (-24.0 + 9.0 * rock) * tilt_env;
                pose.head_rot_deg = (12.0 - 5.0 * rock) * tilt_env;
                pose.dx = 8.0 * tilt_env;
                pose.dy = 3.0 * tilt_env;
                let bat_l = (elapsed * 6.5).sin();
                let bat_r = (elapsed * 6.5 + PI).sin();
                pose.paw_l = Some((-22.0 + 6.0 * bat_l, -28.0 - 10.0 * bat_l.max(0.0), 0.95));
                pose.paw_r = Some((-36.0 + 7.0 * bat_r, -12.0 - 9.0 * bat_r.max(0.0), 0.95));
                pose.ear_l_deg = 8.0 * tilt_env;
                pose.ear_r_deg = -6.0 * tilt_env;
                pose.tail_wave_amp = 22.0;
                pose.tail_wave_phase = elapsed * 5.8;
                pose.fx_yarn_ball = Some(p);
            }
            CuteAction::ToiletPaper => {
                // Image 9: Hilarious grumpy Mochi wrapped tightly in white toilet paper with roll trailing!
                pose.eyes = Eyes::Grumpy;
                pose.mouth = Mouth::Grumpy;
                pose.blush = false;
                let wiggle = (elapsed * 7.5).sin() * env_io;
                pose.rot_deg = 3.6 * wiggle;
                pose.head_rot_deg = -2.8 * wiggle;
                pose.scale_x = 0.96;
                pose.scale_y = 1.03;
                pose.ear_l_deg = -18.0 * env_io;
                pose.ear_r_deg = 18.0 * env_io;
                pose.tail_base_deg = 10.0 * env_io;
                pose.tail_wave_amp = 16.0;
                pose.tail_wave_phase = elapsed * 8.0;
                pose.fx_toilet_paper = Some(p);
            }
            CuteAction::WaterfallCry => {
                // Image 10: Dramatic comedy "khóc hết nước mắt" with rushing twin waterfalls & blue puddle!
                pose.eyes = Eyes::WaterfallCry;
                pose.mouth = Mouth::Wail;
                pose.blush = true;
                let shake = (elapsed * 26.0).sin() * env_io;
                let heave = (0.5 - 0.5 * (elapsed * 6.5).cos()) * env_io;
                pose.dx = 1.6 * shake;
                pose.dy = 2.0 * heave;
                pose.scale_x = 1.03 + 0.03 * heave;
                pose.scale_y = 0.96 - 0.03 * heave;
                pose.head_dy = 2.5 + 2.0 * heave;
                pose.ear_l_deg = -30.0 * env_io;
                pose.ear_r_deg = 30.0 * env_io;
                pose.tail_base_deg = 24.0 * env_io;
                pose.tail_wave_amp = 3.0;
                pose.fx_waterfall_cry = Some(p);
            }
            CuteAction::EatPizza => {
                // Image 11: Cute Mochi holding a cheesy pepperoni pizza slice with both paws, munching happily!
                let chew = (elapsed * 7.2).sin();
                let munch = chew.max(0.0) * env_io;
                pose.eyes = if chew > 0.72 { Eyes::Love } else { Eyes::SparkleBig };
                pose.mouth = if chew > 0.25 { Mouth::Open } else { Mouth::W };
                pose.blush = true;
                pose.scale_x = 1.0 + 0.03 * munch;
                pose.scale_y = 1.0 - 0.025 * munch;
                pose.head_dy = 2.5 * munch;
                pose.head_rot_deg = -3.0 * (elapsed * 3.6).sin() * env_io;
                pose.ear_l_deg = (-4.0 + 6.0 * munch) * env_io;
                pose.ear_r_deg = (4.0 - 6.0 * munch) * env_io;
                pose.paw_l = Some((-14.0, -32.0 - 3.0 * munch, 0.92));
                pose.paw_r = Some((-30.0, -30.0 - 3.0 * munch, 0.92));
                pose.tail_wave_amp = 16.0;
                pose.tail_wave_phase = elapsed * 4.5;
                pose.fx_eat_pizza = Some(p);
            }
            CuteAction::ChristmasTree => {
                // Image 3: Fluffy round Mochi decorated with twinkling multicolor fairy lights + spring star on head!
                pose.eyes = Eyes::SparkleBig;
                pose.mouth = Mouth::W;
                pose.blush = false;
                let sway = (elapsed * 3.4).sin() * env_io;
                let bob = (0.5 - 0.5 * (elapsed * 6.8).cos()) * env_io;
                pose.rot_deg = 3.2 * sway;
                pose.head_rot_deg = -2.4 * sway;
                pose.scale_x = 1.04 - 0.03 * bob;
                pose.scale_y = 0.98 + 0.035 * bob;
                pose.dy = -3.0 * bob;
                pose.ear_l_deg = -5.0 * sway;
                pose.ear_r_deg = 5.0 * sway;
                pose.tail_wave_amp = 15.0;
                pose.tail_wave_phase = elapsed * 3.6;
                pose.fx_christmas_tree = Some(p);
            }
            CuteAction::CozyScarf => {
                // Image 4: Snug striped warm-orange knit scarf wrapped high around cheeks with big cozy eyes peeking over!
                pose.eyes = Eyes::SparkleBig;
                pose.mouth = Mouth::W;
                pose.blush = false;
                let breath = (0.5 - 0.5 * (elapsed * 2.6).cos()) * env_io;
                let nestle = (elapsed * 2.0).sin() * env_io;
                pose.scale_x = 1.06 + 0.025 * breath;
                pose.scale_y = 0.94 - 0.02 * breath;
                pose.dy = 2.0 * env_io;
                pose.head_dy = 3.5 * env_io + 1.5 * breath;
                pose.rot_deg = 2.2 * nestle;
                pose.ear_l_deg = (-8.0 + 3.0 * nestle) * env_io;
                pose.ear_r_deg = (8.0 + 3.0 * nestle) * env_io;
                pose.tail_base_deg = 12.0 * env_io;
                pose.tail_wave_amp = 7.5;
                pose.tail_wave_phase = elapsed * 1.8;
                pose.fx_cozy_scarf = Some(p);
            }
            CuteAction::HoldKnife => {
                // Image 5: Deadpan wide-eyed Mochi casually holding a gleaming cartoon kitchen knife!
                pose.eyes = Eyes::Round;
                pose.mouth = Mouth::Sad;
                pose.blush = false;
                let sway = (elapsed * 2.8).sin() * env_io;
                pose.rot_deg = 2.6 * sway;
                pose.head_rot_deg = -1.8 * sway;
                pose.scale_x = 0.98;
                pose.scale_y = 1.03;
                pose.ear_l_deg = 4.0 * env_io;
                pose.ear_r_deg = -4.0 * env_io;
                pose.tail_base_deg = -6.0 * env_io;
                pose.tail_wave_amp = 11.0;
                pose.tail_wave_phase = elapsed * 4.2;
                pose.fx_hold_knife = Some(p);
            }
            CuteAction::RainUmbrella => {
                // Image 6: Calm soulful Mochi holding a curved white umbrella while raindrops fall & splash!
                pose.eyes = Eyes::Round;
                pose.mouth = Mouth::W;
                pose.blush = false;
                let sway = (elapsed * 1.7).sin() * env_io;
                pose.rot_deg = 1.6 * sway;
                pose.head_rot_deg = -1.2 * sway;
                pose.dy = 2.5 * env_io;
                pose.ear_l_deg = -10.0 * env_io;
                pose.ear_r_deg = 10.0 * env_io;
                pose.tail_base_deg = 8.0 * env_io;
                pose.tail_wave_amp = 7.0;
                pose.tail_wave_phase = elapsed * 1.5;
                pose.fx_rain_umbrella = Some(p);
            }
            CuteAction::Confused => {
                // Image 7: Flattened bewildered Mochi with stiff straight-up tail, tangled scribble bubble & comic `!`!
                pose.eyes = Eyes::Startled;
                pose.mouth = Mouth::Wavy;
                pose.blush = false;
                let jitter = (elapsed * 9.5).sin() * env_io;
                pose.scale_x = 1.0 + 0.18 * env_io;
                pose.scale_y = 1.0 - 0.24 * env_io;
                pose.dy = 13.5 * env_io;
                pose.head_dy = 7.0 * env_io;
                pose.head_rot_deg = 3.0 * jitter;
                pose.ear_l_deg = 12.0 * env_io;
                pose.ear_r_deg = -12.0 * env_io;
                // Stiff straight-up alert tail matching Image 7!
                pose.tail_base_deg = -40.0 * env_io;
                pose.tail_curl_deg = -6.0 * env_io;
                pose.tail_wave_amp = 3.5;
                pose.tail_wave_phase = elapsed * 9.0;
                pose.fx_confused = Some(p);
            }
            CuteAction::LowBattery => {
                // Image 8: Exhausted melted Mochi lying flat with blinking crimson low-battery indicator overhead!
                pose.eyes = Eyes::Round;
                pose.mouth = Mouth::Sad;
                pose.blush = false;
                let sigh = (0.5 - 0.5 * (elapsed * 1.9).cos()) * env_io;
                pose.scale_x = 1.0 + (0.24 + 0.04 * sigh) * env_io;
                pose.scale_y = 1.0 - (0.34 + 0.03 * sigh) * env_io;
                pose.dy = 18.0 * env_io + 2.0 * sigh;
                pose.head_dy = 10.0 * env_io + 1.5 * sigh;
                pose.ear_l_deg = -26.0 * env_io;
                pose.ear_r_deg = 26.0 * env_io;
                pose.tail_base_deg = 28.0 * env_io;
                pose.tail_wave_amp = 2.0;
                pose.fx_low_battery = Some(p);
            }
            CuteAction::SoulBurn => {
                // Image 9: Innocent blushy Mochi standing calmly in front while its fiery furious soul erupts behind!
                pose.eyes = Eyes::SparkleBig;
                pose.mouth = Mouth::W;
                pose.blush = true;
                let tremor = (elapsed * 24.0).sin() * env_io;
                pose.dx = 0.8 * tremor;
                pose.scale_x = 1.0;
                pose.scale_y = 1.01;
                pose.ear_l_deg = -3.0 * env_io;
                pose.ear_r_deg = 3.0 * env_io;
                pose.tail_wave_amp = 18.0;
                pose.tail_wave_phase = elapsed * 8.0;
                pose.fx_soul_burn = Some(p);
            }
            CuteAction::SickBlanket => {
                // Image 10: Pitiful big-eyed Mochi tucked snugly under a puffy white blanket, shivering continuously!
                pose.eyes = Eyes::Round;
                pose.mouth = Mouth::Sad;
                pose.blush = false;
                let shiver = (elapsed * 30.0).sin() * env_io;
                let chill_pulse = (0.5 + 0.5 * (elapsed * 3.8).sin()) * env_io;
                pose.dx = (1.8 + 1.1 * chill_pulse) * shiver;
                pose.dy = 8.0 * env_io;
                pose.scale_x = 1.04;
                pose.scale_y = 0.90;
                pose.head_dy = 6.0 * env_io;
                pose.ear_l_deg = -28.0 * env_io;
                pose.ear_r_deg = 28.0 * env_io;
                pose.tail_base_deg = 24.0 * env_io;
                pose.tail_wave_amp = 2.5;
                pose.fx_sick_blanket = Some(p);
            }
            CuteAction::BubbleBath => {
                // Image 11: Relaxing spa Mochi inside a white clawfoot bathtub with towel turban, bubbles & rubber ducky!
                pose.eyes = Eyes::SparkleBig;
                pose.mouth = Mouth::W;
                pose.blush = true;
                let bob = (elapsed * 2.5).sin() * env_io;
                pose.dy = (-4.0 + 2.8 * bob) * env_io;
                pose.rot_deg = 2.0 * (elapsed * 1.9).sin() * env_io;
                pose.head_rot_deg = -2.2 * (elapsed * 1.9).sin() * env_io;
                pose.ear_l_deg = -14.0 * env_io;
                pose.ear_r_deg = 14.0 * env_io;
                pose.tail_base_deg = -16.0 * env_io;
                pose.tail_curl_deg = 18.0 * env_io;
                pose.tail_wave_amp = 10.0;
                pose.tail_wave_phase = elapsed * 2.6;
                pose.fx_bubble_bath = Some(p);
            }
            CuteAction::ToiletTime => {
                // Image 12: Casual Mochi sitting on a white toilet scrolling a smartphone with footstool & smiley badge!
                pose.eyes = Eyes::Round;
                pose.mouth = if (elapsed * 3.0).sin() > 0.25 { Mouth::Open } else { Mouth::W };
                pose.blush = false;
                let scroll_nod = (elapsed * 3.4).sin() * env_io;
                pose.dy = -9.0 * env_io;
                pose.head_dy = (2.5 + 1.5 * scroll_nod) * env_io;
                pose.head_rot_deg = (3.5 + 2.0 * scroll_nod) * env_io;
                pose.scale_x = 0.94;
                pose.scale_y = 1.0;
                pose.ear_l_deg = -6.0 * env_io;
                pose.ear_r_deg = 6.0 * env_io;
                pose.tail_base_deg = 6.0 * env_io;
                pose.tail_wave_amp = 8.0;
                pose.tail_wave_phase = elapsed * 2.2;
                pose.fx_toilet_time = Some(p);
            }
            CuteAction::Fishbowl => {
                // Image 13: Liquid-cat Mochi curled snugly inside a clear glass fishbowl with paw beans pressed on glass!
                pose.eyes = Eyes::SparkleBig;
                pose.mouth = Mouth::W;
                pose.blush = false;
                let rock = (elapsed * 2.4).sin() * env_io;
                pose.rot_deg = 4.2 * rock;
                pose.head_rot_deg = -3.0 * rock;
                pose.scale_x = 1.0 + 0.08 * env_io;
                pose.scale_y = 1.0 - 0.12 * env_io;
                pose.dy = 6.0 * env_io;
                pose.head_dy = 4.0 * env_io;
                pose.ear_l_deg = -10.0 * env_io;
                pose.ear_r_deg = 10.0 * env_io;
                // Tail draped playfully up and over the fishbowl rim!
                pose.tail_base_deg = -34.0 * env_io;
                pose.tail_curl_deg = -18.0 * env_io;
                pose.tail_wave_amp = 10.0;
                pose.tail_wave_phase = elapsed * 3.0;
                pose.fx_fishbowl = Some(p);
            }
            CuteAction::PlayGuitar => {
                // Image 2: Badass rockstar Mochi shredding a sleek black & white electric guitar on the beat!
                let beat = (bp.fract() as f32) * TAU;
                let riff = (elapsed * 11.5).sin();
                let bang = 0.5 - 0.5 * beat.cos();
                pose.eyes = Eyes::Grumpy;
                pose.mouth = Mouth::Grumpy;
                pose.blush = false;
                pose.rot_deg = (-5.5 + 3.2 * beat.sin()) * env_io;
                pose.head_rot_deg = (4.5 - 5.5 * bang) * env_io;
                pose.head_dy = 3.5 * bang * env_io;
                pose.scale_x = 1.03 - 0.04 * bang;
                pose.scale_y = 0.97 + 0.05 * bang;
                pose.dy = -4.5 * bang * env_io;
                pose.ear_l_deg = (-14.0 + 7.0 * bang) * env_io;
                pose.ear_r_deg = (14.0 - 7.0 * bang) * env_io;
                pose.tail_base_deg = -22.0 * env_io;
                pose.tail_wave_amp = 24.0;
                pose.tail_wave_phase = elapsed * 7.5 + riff * 0.4;
                pose.fx_play_guitar = Some(p);
            }
            CuteAction::PlayPiano => {
                // Image 3: Bongo Cat Mochi happily tapping a red isometric mini synthesizer keyboard!
                let tap = (bp * 2.0 * TAU as f64) as f32;
                let l_up = (tap.sin() * 0.5 + 0.5).clamp(0.0, 1.0);
                let r_up = ((-tap.sin()) * 0.5 + 0.5).clamp(0.0, 1.0);
                let sway = (bp * 0.5 * TAU as f64).cos() as f32;
                pose.eyes = Eyes::SparkleBig;
                pose.mouth = Mouth::W;
                pose.blush = true;
                pose.rot_deg = -3.8 * sway * env_io;
                pose.head_rot_deg = -3.2 * sway * env_io;
                pose.dy = (-6.0 - 2.5 * (l_up - r_up).abs()) * env_io;
                pose.scale_x = 1.02 - 0.025 * l_up;
                pose.scale_y = 0.98 + 0.03 * r_up;
                pose.ear_l_deg = (-6.0 + 5.0 * l_up) * env_io;
                pose.ear_r_deg = (6.0 - 5.0 * r_up) * env_io;
                pose.tail_wave_amp = 15.0;
                pose.tail_wave_phase = elapsed * 4.2;
                pose.fx_play_piano = Some(p);
            }
            CuteAction::PlayDrums => {
                // Image 4: High-energy drummer Mochi pounding snare, kick drum & shimmering cymbals on beat!
                let beat = (bp.fract() as f32) * TAU;
                let hit = 0.5 - 0.5 * (2.0 * beat).cos();
                let alt = beat.sin();
                pose.eyes = Eyes::Edm;
                pose.mouth = Mouth::Open;
                pose.blush = true;
                pose.rot_deg = 4.8 * alt * env_io;
                pose.head_rot_deg = -3.8 * alt * env_io;
                pose.scale_x = 1.04 - 0.06 * hit;
                pose.scale_y = 0.96 + 0.07 * hit;
                pose.dy = (-7.0 - 5.0 * hit) * env_io;
                pose.ear_l_deg = (-10.0 - 6.0 * hit) * env_io;
                pose.ear_r_deg = (10.0 + 6.0 * hit) * env_io;
                pose.tail_base_deg = -14.0 * env_io;
                pose.tail_wave_amp = 22.0;
                pose.tail_wave_phase = elapsed * 8.0;
                pose.fx_play_drums = Some(p);
            }
            CuteAction::PlayTrumpet => {
                // Image 5: Cool headphones-and-shades Mochi blowing a gleaming chrome trumpet & pumping valves!
                let beat = (bp.fract() as f32) * TAU;
                let groove = beat.cos();
                let puff = 0.5 - 0.5 * (beat * 0.5).cos();
                pose.eyes = Eyes::DiscoShades;
                pose.mouth = Mouth::SingO;
                pose.blush = true;
                pose.headphones = true;
                pose.rot_deg = (-4.0 + 3.2 * groove) * env_io;
                pose.head_rot_deg = (-4.5 + 3.0 * groove) * env_io;
                pose.scale_x = 1.03 + 0.03 * puff;
                pose.scale_y = 0.98 - 0.02 * puff;
                pose.dy = (-3.5 - 3.0 * puff) * env_io;
                pose.ear_l_deg = -5.0 * env_io;
                pose.ear_r_deg = 5.0 * env_io;
                pose.tail_wave_amp = 16.0;
                pose.tail_wave_phase = elapsed * 4.6;
                pose.fx_play_trumpet = Some(p);
            }
        }
    } else {
        // Base Mood Animations — driven by continuous monotonic `beat_phase` (ZERO phase jump on BPM change!)
        // with natural Cat Cursor ear postures, 2-mass head follow-through, and upright traveling-wave tail!
        match st.mood {
            Mood::Idle => {
                let s = (t / 4.2 * TAU).sin() * 0.5 + 0.5;
                pose.scale_x = 1.0 + 0.024 * s;
                pose.scale_y = 1.0 - 0.024 * s;
                pose.dy = 1.2 * s;
                pose.head_dy = 0.8 * s;
                pose.ear_l_deg = -2.0 * s;
                pose.ear_r_deg = 2.0 * s;
                pose.tail_base_deg = 0.0;
                pose.tail_wave_amp = 8.5;
                pose.tail_wave_phase = t * 1.6;
                pose.tail_curl_deg = -4.0;
            }
            Mood::Chill => {
                let p = ((bp * 0.5).fract() as f32) * TAU;
                pose.rot_deg = -2.2 * p.cos();
                pose.head_rot_deg = -2.6 * (p - 0.45).cos();
                let bounce = 0.5 - 0.5 * (2.0 * p).cos();
                pose.scale_x = 1.028 - 0.043 * bounce;
                pose.scale_y = 0.972 + 0.050 * bounce;
                pose.dy = 1.0 - 5.0 * bounce;
                pose.ear_l_deg = -5.0 * bounce + 2.5 * p.sin();
                pose.ear_r_deg = 5.0 * bounce + 2.5 * p.sin();
                pose.tail_base_deg = -2.0;
                pose.tail_wave_amp = 13.0;
                pose.tail_wave_phase = p;
                pose.tail_curl_deg = -5.0;
            }
            Mood::Edm => {
                let frac = bp.fract() as f32;
                let jump = 0.5 - 0.5 * (frac * TAU).cos();
                let punch = 0.75 + 0.50 * st.smooth_bass.clamp(0.0, 1.0);
                let hi_bounce = st.smooth_high.clamp(0.0, 1.0) * 8.0;
                pose.scale_x = 1.09 - 0.16 * jump;
                pose.scale_y = 0.90 + 0.19 * jump;
                pose.dy = 2.5 - 16.5 * jump * punch.min(1.15);
                pose.head_dy = -4.0 * jump;
                pose.ear_l_deg = -10.0 * jump - hi_bounce;
                pose.ear_r_deg = 10.0 * jump + hi_bounce;
                pose.tail_base_deg = -6.0;
                pose.tail_wave_amp = 18.5;
                pose.tail_wave_phase = ((bp / 0.85).fract() as f32) * TAU;
                pose.tail_curl_deg = -6.0;
                pose.bass_ring = Some(frac);
            }
            Mood::Sad => {
                // Adorable pitiful crying kitten: soft sighing sway + periodic gentle sniffle/sob shiver,
                // drooped trembling ears, bowed head, and quiet curled tail.
                let breath = (t / 4.2 * TAU).sin() * 0.5 + 0.5;
                let sway = (t / 4.2 * TAU).cos();
                let sob_cyc = (t / 2.7).fract();
                let (sob_hitch, shiver) = if (0.68..=0.94).contains(&sob_cyc) {
                    let u = (sob_cyc - 0.68) / 0.26;
                    let env = (u * PI).sin();
                    let hitch = (u * TAU * 1.5).sin().max(0.0) * env;
                    let shiv = (u * TAU * 4.0).sin() * env;
                    (hitch, shiv)
                } else {
                    (0.0, 0.0)
                };
                pose.scale_x = 1.018 + 0.018 * breath - 0.026 * sob_hitch;
                pose.scale_y = 0.982 - 0.018 * breath + 0.032 * sob_hitch;
                pose.dx = 0.9 * shiver;
                pose.dy = 1.4 * breath - 2.6 * sob_hitch;
                pose.rot_deg = -2.2 * sway + 1.2 * shiver;
                pose.head_dy = 2.8 + 1.4 * breath - 2.2 * sob_hitch;
                pose.head_rot_deg = -3.6 * (t / 4.2 * TAU).sin() + 1.5 * shiver;
                // Pitifully drooped ears with gentle sniffle quiver
                pose.ear_l_deg = -24.0 - 2.5 * breath - 4.5 * sob_hitch;
                pose.ear_r_deg = 24.0 + 2.5 * breath + 4.5 * sob_hitch;
                pose.tail_base_deg = 22.0;
                pose.tail_wave_amp = 2.4;
                pose.tail_wave_phase = t * 0.85;
                pose.tail_curl_deg = 14.0;
                pose.tail_dy = 2.0;
            }
            Mood::Love => {
                let frac = (now / 1.35).fract() as f32;
                let jump = 0.5 - 0.5 * (frac * TAU).cos();
                pose.scale_x = 1.035 - 0.07 * jump;
                pose.scale_y = 0.965 + 0.083 * jump;
                pose.dy = -9.0 * jump;
                pose.rot_deg = (frac * TAU).sin() * 1.8;
                pose.head_rot_deg = (frac * TAU).sin() * 3.5;
                pose.ear_l_deg = -6.0 + 8.0 * jump;
                pose.ear_r_deg = 6.0 - 8.0 * jump;
                pose.tail_base_deg = -6.0;
                pose.tail_wave_amp = 18.0;
                pose.tail_wave_phase = (now / 0.68).fract() as f32 * TAU;
                pose.tail_curl_deg = -8.0;
            }
            Mood::Sleep => {
                // Keep Mochi's normal upright plump silhouette while sleeping (closed eyes + calm breath, no squashing).
                let s = (t / 5.2 * TAU).sin() * 0.5 + 0.5;
                pose.scale_x = 1.0 + 0.022 * s;
                pose.scale_y = 1.0 - 0.022 * s;
                pose.dy = 1.0 * s;
                pose.head_dy = 0.8 * s;
                pose.ear_l_deg = -4.0 - 1.5 * s;
                pose.ear_r_deg = 4.0 + 1.5 * s;
                pose.tail_base_deg = 4.0;
                pose.tail_wave_amp = 2.4;
                pose.tail_wave_phase = t * 0.6;
                pose.tail_curl_deg = 4.0;
                pose.tail_dy = 0.0;
            }
            Mood::Loading => {
                let s = (t / 2.8 * TAU).sin();
                pose.rot_deg = 3.5 * s;
                pose.head_rot_deg = 5.0 * s;
                pose.scale_x = 1.0 + 0.015 * (0.5 - 0.5 * (t / 1.4 * TAU).cos());
                pose.scale_y = 1.0 - 0.015 * (0.5 - 0.5 * (t / 1.4 * TAU).cos());
                pose.ear_l_deg = 5.0 * s;
                pose.ear_r_deg = 5.0 * s;
                pose.tail_base_deg = 2.0;
                pose.tail_wave_amp = 9.0;
                pose.tail_wave_phase = t * 2.8;
                pose.loading_shimmer = Some((now / 1.6).fract() as f32);
            }
            Mood::Offline => {
                let frac = (now / 2.4).fract() as f32;
                if frac < 0.35 {
                    let env = (frac / 0.35 * PI).sin();
                    let s = (frac / 0.1 * TAU).sin() * env;
                    pose.dx = s * 2.0;
                    pose.rot_deg = s * 0.8;
                }
                pose.ear_l_deg = -16.0;
                pose.ear_r_deg = 16.0;
                pose.tail_base_deg = 18.0;
                pose.tail_wave_amp = 3.5;
                pose.tail_curl_deg = 12.0;
                pose.tail_dy = 2.0;
            }
            Mood::Lyrics => {
                // Karaoke stage performance: overhead spotlight, handheld glowing mesh mic,
                // expressive left paw, and soulful 6-phrase eye & singing-mouth choreography.
                let p = ((bp / 2.2).fract() as f32) * TAU;
                let sway = p.cos();
                let bounce = 0.5 - 0.5 * (2.0 * p).cos();
                pose.rot_deg = -4.2 * sway;
                pose.head_rot_deg = -3.8 * (p - 0.35).cos();
                pose.scale_x = 1.03 - 0.045 * bounce;
                pose.scale_y = 0.97 + 0.055 * bounce;
                pose.dy = -4.5 * bounce;
                pose.ear_l_deg = -6.0 * bounce + 4.0 * sway;
                pose.ear_r_deg = 6.0 * bounce + 4.0 * sway;
                pose.tail_base_deg = -3.0;
                pose.tail_wave_amp = 14.0;
                pose.tail_wave_phase = p;
                pose.tail_curl_deg = -5.0;
                // Left paw lifted gently at the left chest/cheek in rhythm with the song.
                pose.paw_l = Some((-28.0 - 3.5 * sway, -38.0 - 4.5 * bounce, 0.96 + 0.06 * bounce));
                pose.karaoke_phase = Some((now * 0.85).fract() as f32);
                let phrase = ((bp / 1.5).floor() as u64) % 6;
                let (eyes, mouth) = match phrase {
                    0 => (Eyes::KaraokeOpen, Mouth::W),
                    1 => (Eyes::KaraokeSoul, Mouth::KaraokeO),
                    2 => (Eyes::KaraokeOpen, Mouth::KaraokeO),
                    3 => (Eyes::Love, Mouth::KaraokeSmile),
                    4 => (Eyes::KaraokeOpen, Mouth::W),
                    _ => (Eyes::KaraokeSoul, Mouth::KaraokeO),
                };
                pose.eyes = eyes;
                pose.mouth = mouth;
            }
            Mood::Spatial => {
                let s = (t / 4.6 * TAU).sin() * 0.5 + 0.5;
                pose.scale_x = 1.015 - 0.025 * s;
                pose.scale_y = 0.985 + 0.035 * s;
                pose.dy = -5.0 * s;
                pose.ear_l_deg = -4.0;
                pose.ear_r_deg = 4.0;
                pose.tail_wave_amp = 11.5;
                pose.tail_wave_phase = t * 1.4;
                pose.tail_curl_deg = -4.0;
                pose.headphones = true;
                pose.sonic_phase = Some((now / 2.8).fract() as f32);
            }
            Mood::Dj => {
                // Image 1: Crisp DJ Mochi grooving behind a paw-print vinyl turntable deck & scratching on beat!
                let p = (bp.fract() as f32) * TAU;
                let scratch = (p * 2.0).sin();
                pose.rot_deg = -3.4 * p.cos();
                pose.head_rot_deg = -4.2 * (p - 0.3).cos();
                let up = p.sin() * 0.5 + 0.5;
                pose.scale_x = 1.03 - 0.045 * up;
                pose.scale_y = 0.97 + 0.055 * up;
                pose.dy = -8.0 - 3.5 * up;
                pose.ear_l_deg = -7.0 * up;
                pose.ear_r_deg = 7.0 * up;
                pose.tail_base_deg = -10.0;
                pose.tail_wave_amp = 18.0;
                pose.tail_wave_phase = p;
                pose.tail_curl_deg = -6.0;
                pose.vinyl_deck = true;
                pose.paw_l = Some((-8.0 + 8.0 * scratch, -18.0 - 4.0 * up, 0.96));
                pose.paw_r = Some((-4.0 - 7.0 * scratch, -16.0 + 4.0 * up, 0.96));
            }
            Mood::Disco => {
                // Groovy disco boogie: continuous integrated beat_phase + C∞ smooth bounce!
                let p = ((bp / 1.45).fract() as f32) * TAU;
                let sway = p.cos();
                let bounce = 0.5 - 0.5 * (2.0 * p).cos();
                pose.rot_deg = -5.4 * sway;
                pose.head_rot_deg = -4.5 * (p - 0.35).cos();
                pose.scale_x = 1.04 - 0.06 * bounce;
                pose.scale_y = 0.96 + 0.07 * bounce;
                pose.dy = -5.5 * bounce;
                pose.ear_l_deg = -7.0 * bounce + 4.5 * sway;
                pose.ear_r_deg = 7.0 * bounce + 4.5 * sway;
                pose.tail_base_deg = -5.0;
                pose.tail_wave_amp = 17.5;
                pose.tail_wave_phase = p;
                pose.tail_curl_deg = -6.0;
                let l_up = (p.sin() * 0.5 + 0.5).clamp(0.0, 1.0);
                let r_up = ((-p.sin()) * 0.5 + 0.5).clamp(0.0, 1.0);
                pose.paw_l = Some((-14.0 - 4.0 * l_up, -10.0 - 14.0 * l_up, 0.92 + 0.14 * l_up));
                pose.paw_r = Some((16.0 + 4.0 * r_up, -10.0 - 14.0 * r_up, 0.92 + 0.14 * r_up));
                pose.disco_phase = Some((now * 0.55).fract() as f32);
            }
            Mood::MaxVol => {
                let p = ((now / 0.14).fract() as f32) * TAU;
                pose.dx = p.sin() * 1.8;
                pose.dy = p.cos() * 1.2;
                pose.scale_x = 1.045 + 0.015 * p.sin();
                pose.scale_y = 0.945 - 0.015 * p.sin();
                // Ears pinned flat back against loud speakers!
                pose.ear_l_deg = -26.0;
                pose.ear_r_deg = 26.0;
                pose.tail_base_deg = 16.0;
                pose.tail_wave_amp = 8.0;
                pose.tail_wave_phase = p;
                pose.tail_curl_deg = 10.0;
            }
            Mood::Shazam => {
                // Replaced old `?` searching animation with the new Confused ("bối rối") state!
                let jitter = (t * 9.5).sin();
                pose.eyes = Eyes::Startled;
                pose.mouth = Mouth::Wavy;
                pose.blush = false;
                pose.scale_x = 1.18;
                pose.scale_y = 0.76;
                pose.dy = 13.5;
                pose.head_dy = 7.0;
                pose.head_rot_deg = 3.0 * jitter;
                pose.ear_l_deg = 12.0;
                pose.ear_r_deg = -12.0;
                pose.tail_base_deg = -40.0;
                pose.tail_curl_deg = -6.0;
                pose.tail_wave_amp = 3.5;
                pose.tail_wave_phase = t * 9.0;
                pose.fx_confused = Some(0.5);
            }
            Mood::DeepSleep => {
                // Upright relaxed sleep pose with gentle breathing & sleep bubble (no body flattening).
                let s = (t / 5.6 * TAU).sin() * 0.5 + 0.5;
                pose.scale_x = 1.0 + 0.026 * s;
                pose.scale_y = 1.0 - 0.026 * s;
                pose.dy = 1.2 * s;
                pose.head_dy = 1.0 * s;
                pose.ear_l_deg = -5.5 - 1.5 * s;
                pose.ear_r_deg = 5.5 + 1.5 * s;
                pose.tail_base_deg = 6.0;
                pose.tail_wave_amp = 1.8;
                pose.tail_wave_phase = t * 0.5;
                pose.tail_curl_deg = 6.0;
                pose.tail_dy = 0.0;
                pose.sleep_bubble = Some(s);
            }
        }
    }

    pose
}

// ================================================================== Rendering

/// Derive a harmonious 5-stop luminous rim, 3-stop belly gradient, and glow directly from
/// the playing track's poster accent when "Viền Mochi theo màu bài hát" is enabled.
fn poster_harmonized_spec(mut base: MoodSpec, poster: Color32) -> MoodSpec {
    let deep = theme::lerp_color(poster, Color32::from_rgb(18, 16, 28), 0.36);
    let hi = theme::lerp_color(poster, Color32::WHITE, 0.72);
    let soft = theme::lerp_color(poster, Color32::WHITE, 0.34);
    let shimmer = theme::lerp_color(poster, Color32::from_rgb(245, 228, 255), 0.22);
    base.rim = [deep, poster, hi, soft, shimmer];
    base.belly = [poster, hi, soft];
    base.glow = poster;
    base
}

/// Paint Mochi Neon strictly anchored at its initial perch (`anchor_bottom_center`,
/// centered above the Play button on the floating dock) with Cat Cursor physics,
/// articulated ears, sleek tapered Cat Cursor tail, and big gaze-tracking eyes.
#[allow(dead_code)]
pub fn paint_on_toolbar(
    st: &mut MascotState,
    ui: &mut Ui,
    anchor_bottom_center: Pos2,
    screen: Rect,
    sig: Signals,
    now: f64,
) {
    // Compact stage matching Mochi v1.5.3: ~57px body width (`svg_scale = 0.285`).
    paint_with_scale(st, ui, anchor_bottom_center, screen, sig, now, 0.285, true);
}

/// Paint Mochi scaled proportionally by `scale_mult` (e.g. `0.65` on Mini View — scaling Mochi,
/// whiskers, sleep `z z z`, particles, and comic speech bubble uniformly).
#[allow(dead_code)]
pub fn paint_on_toolbar_scaled(
    st: &mut MascotState,
    ui: &mut Ui,
    anchor_bottom_center: Pos2,
    screen: Rect,
    sig: Signals,
    now: f64,
    scale_mult: f32,
) {
    let sc = 0.285 * scale_mult.clamp(0.35, 2.0);
    paint_with_scale(st, ui, anchor_bottom_center, screen, sig, now, sc, true);
}

/// Paint Mochi on its own dedicated topmost `Order::Middle` layer (strictly sized to `hit_rect`
/// for pointer events, unclipped to `screen` for visuals) directly from `ctx`, so hover, click,
/// and right-click work reliably across Home, Explore, Library, Playlist, Artist, Search,
/// Settings, Queue drawer, Now Playing (Cover/Lyrics/Video/Up Next), and Mini View.
#[allow(clippy::too_many_arguments)]
pub fn paint_on_ctx_scaled(
    st: &mut MascotState,
    ctx: &egui::Context,
    anchor_bottom_center: Pos2,
    screen: Rect,
    sig: Signals,
    now: f64,
    scale_mult: f32,
    opacity: f32,
) {
    let sc = 0.285 * scale_mult.clamp(0.35, 2.0);
    paint_interactive_layer(st, ctx, anchor_bottom_center, screen, sig, now, sc, opacity);
}

/// Compute non-overlapping side placement for Mochi's right-click Appearance Picker popup.
/// Returns `(anchor_pos, child_align, compact_mode)` such that the popup sits cleanly to the
/// LEFT or RIGHT of `hit_rect` without obscuring Mochi (even inside the `414×158` Mini View Pill).
fn appearance_picker_placement(hit_rect: Rect, screen: Rect) -> (Pos2, egui::Align2, bool) {
    let left_avail = (hit_rect.left() - screen.left()).max(0.0);
    let right_avail = (screen.right() - hit_rect.right()).max(0.0);
    let place_left = left_avail >= right_avail;
    let best_side_avail = left_avail.max(right_avail);
    let short_win = screen.height() < 220.0;
    let compact = short_win || best_side_avail < 264.0;
    let side_gap = if compact { 8.0 } else { 14.0 };
    let anchor_x = if place_left {
        (hit_rect.left() - side_gap).max(screen.left() + 4.0)
    } else {
        (hit_rect.right() + side_gap).min(screen.right() - 4.0)
    };
    let (anchor_y, child_align) = if short_win {
        (
            screen.center().y,
            if place_left { egui::Align2::RIGHT_CENTER } else { egui::Align2::LEFT_CENTER },
        )
    } else {
        (
            (hit_rect.bottom() + 4.0).min(screen.bottom() - 8.0),
            if place_left { egui::Align2::RIGHT_BOTTOM } else { egui::Align2::LEFT_BOTTOM },
        )
    };
    (pos2(anchor_x, anchor_y), child_align, compact)
}

fn paint_appearance_picker_popup(
    ui: &mut Ui,
    st: &mut MascotState,
    song_accent: Option<Color32>,
    compact: bool,
) {
    let content_w = if compact { 152.0 } else { 214.0 };
    let margin = if compact {
        egui::Margin::symmetric(3, 2)
    } else {
        egui::Margin::symmetric(8, 6)
    };
    let head_font = if compact { theme::semibold(11.0) } else { theme::semibold(12.5) };
    let meta_font = if compact { theme::regular(10.0) } else { theme::regular(11.0) };
    let fur_sz = if compact { 18.5 } else { 23.0 };
    let fur_gap = if compact { 3.5 } else { 6.0 };
    let eye_sz = fur_sz;
    let eye_gap_x = fur_gap;
    let eye_gap_y = if compact { 4.0 } else { 7.0 };
    let pill_w = if compact { 7.0 * fur_sz + 6.0 * fur_gap } else { 7.0 * 23.0 + 6.0 * 6.0 };
    let pill_h = if compact { 21.0 } else { 26.0 };
    let pill_font = if compact { theme::semibold(10.5) } else { theme::semibold(11.5) };

    ui.set_min_width(content_w);
    ui.set_max_width(content_w);
    egui::Frame::NONE
        .inner_margin(margin)
        .show(ui, |ui| {
            // Section 1: 7 Cat-Coat Fur Skins
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(if compact { "Màu lông" } else { "Màu lông Mochi" }).font(head_font.clone()).color(theme::text()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(st.fur_skin.label())
                            .font(meta_font.clone())
                            .color(theme::text_meta()),
                    );
                });
            });
            ui.add_space(if compact { 3.0 } else { 6.0 });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = fur_gap;
                for &skin in &FurSkin::ALL {
                    let selected = st.fur_skin == skin;
                    let (rect, sresp) = ui.allocate_exact_size(vec2(fur_sz, fur_sz), Sense::click());
                    let sresp = sresp
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(skin.label());
                    let c = rect.center();
                    let r = fur_sz * 0.40;
                    let p = ui.painter();
                    if selected {
                        p.circle_stroke(c, r + if compact { 2.0 } else { 2.6 }, Stroke::new(1.7, Color32::WHITE));
                    } else if sresp.hovered() {
                        p.circle_stroke(c, r + if compact { 1.7 } else { 2.2 }, Stroke::new(1.2, theme::glass(0.45)));
                    }
                    paint_fur_swatch(p, c, r, skin);
                    if sresp.clicked() {
                        st.fur_skin = skin;
                    }
                }
            });
            ui.add_space(if compact { 4.0 } else { 8.0 });
            let (div_r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
            ui.painter().rect_filled(div_r, 0.0, theme::glass(0.12));
            ui.add_space(if compact { 4.0 } else { 7.0 });

            // Section 2: 14 Static Eye Colors (2×7 aligned with 7 Fur Skins) + FollowSong
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(if compact { "Màu mắt" } else { "Màu mắt Mochi" }).font(head_font).color(theme::text()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(st.eye_color.label())
                            .font(meta_font)
                            .color(theme::text_meta()),
                    );
                });
            });
            ui.add_space(if compact { 3.0 } else { 7.0 });
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = eye_gap_y;
                for row in EyeColor::STATIC_SWATCHES.chunks(7) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = eye_gap_x;
                        for &ec in row {
                            let selected = st.eye_color == ec;
                            let ((l_col, _), (r_col, _)) = ec.colors();
                            let is_black = ec == EyeColor::Black;
                            let (rect, sresp) = ui.allocate_exact_size(vec2(eye_sz, eye_sz), Sense::click());
                            let sresp = sresp
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text(ec.label());
                            let c = rect.center();
                            let r = eye_sz * 0.42;
                            let p = ui.painter();
                            if selected {
                                p.circle_stroke(c, r + if compact { 2.2 } else { 3.0 }, Stroke::new(1.7, Color32::WHITE));
                            } else if sresp.hovered() {
                                p.circle_stroke(c, r + if compact { 1.8 } else { 2.5 }, Stroke::new(1.2, theme::glass(0.45)));
                            }
                            if l_col == r_col {
                                p.circle_filled(c, r, l_col);
                            } else {
                                p.circle_filled(c, r, r_col);
                                let mut left_half = Vec::with_capacity(14);
                                for i in 0..=12 {
                                    let ang = std::f32::consts::FRAC_PI_2 + PI * (i as f32 / 12.0);
                                    left_half.push(pos2(c.x + ang.cos() * r, c.y + ang.sin() * r));
                                }
                                p.add(egui::Shape::convex_polygon(left_half, l_col, Stroke::NONE));
                            }
                            if is_black {
                                p.circle_stroke(c, r, Stroke::new(1.3, Color32::from_rgba_unmultiplied(240, 244, 255, 220)));
                            }
                            p.circle_filled(c, r * 0.46, Color32::from_rgb(8, 10, 20));
                            p.circle_filled(c + vec2(-r * 0.18, -r * 0.18), r * 0.18, Color32::WHITE);
                            if sresp.clicked() {
                                st.eye_color = ec;
                            }
                        }
                    });
                }
                // Option 13: Follow dominant color of the playing song!
                let follow_sel = st.eye_color == EyeColor::FollowSong;
                let live_accent = song_accent.unwrap_or(hex(0xFFD046));
                let (prect, presp) = ui.allocate_exact_size(vec2(pill_w, pill_h), Sense::click());
                let presp = presp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Tự động đổi màu mắt theo màu chủ đạo của bài hát đang phát");
                let pp = ui.painter();
                let bg = if follow_sel {
                    theme::glass(0.20)
                } else if presp.hovered() {
                    theme::glass(0.12)
                } else {
                    theme::glass(0.06)
                };
                let stroke = if follow_sel {
                    Stroke::new(1.5, Color32::WHITE)
                } else {
                    Stroke::new(1.0, theme::glass(0.18))
                };
                let cr = pill_h * 0.5;
                pp.rect_filled(prect, cr, bg);
                pp.rect_stroke(prect, cr, stroke, StrokeKind::Inside);
                let label_g = pp.layout_no_wrap(
                    "Theo màu bài hát".to_string(),
                    pill_font,
                    theme::text(),
                );
                let dot_d = if compact { 10.4 } else { 12.4 };
                let gap = if compact { 5.5 } else { 7.0 };
                let sx = prect.center().x - (dot_d + gap + label_g.size().x) * 0.5;
                let dot_c = pos2(sx + dot_d * 0.5, prect.center().y);
                let dot_r = dot_d * 0.5;
                pp.circle_filled(dot_c, dot_r, live_accent);
                pp.circle_filled(dot_c, dot_r * 0.45, Color32::from_rgb(8, 10, 20));
                pp.circle_filled(dot_c + vec2(-dot_r * 0.2, -dot_r * 0.2), (dot_r * 0.18).max(0.9), Color32::WHITE);
                pp.galley(
                    pos2(sx + dot_d + gap, prect.center().y - label_g.size().y * 0.5),
                    label_g,
                    theme::text(),
                );
                if presp.clicked() {
                    st.eye_color = EyeColor::FollowSong;
                }
            });
        });
}

#[allow(clippy::too_many_arguments)]
fn paint_interactive_layer(
    st: &mut MascotState,
    ctx: &egui::Context,
    anchor_bottom_center: Pos2,
    screen: Rect,
    sig: Signals,
    now: f64,
    svg_scale: f32,
    opacity: f32,
) {
    let body_w = 200.0 * svg_scale;
    let body_h = 168.0 * svg_scale;
    let hit_rect = Rect::from_min_max(
        pos2(anchor_bottom_center.x - body_w * 0.54, anchor_bottom_center.y - body_h),
        pos2(anchor_bottom_center.x + body_w * 0.54, anchor_bottom_center.y - 0.5),
    );
    let area_id = egui::Id::unique("mochi-neon-mascot-layer");
    let layer = egui::LayerId::new(egui::Order::Middle, area_id);
    ctx.move_to_top(layer);
    egui::Area::new(area_id)
        .order(egui::Order::Middle)
        .fixed_pos(hit_rect.min)
        .constrain(false)
        .show(ctx, |area_ui| {
            area_ui.spacing_mut().item_spacing = Vec2::ZERO;
            if opacity < 0.999 {
                area_ui.multiply_opacity(opacity.clamp(0.0, 1.0));
            }
            paint_with_scale_inner(st, area_ui, anchor_bottom_center, screen, sig, now, svg_scale, true, true);
        });
}

#[allow(clippy::too_many_arguments)]
fn paint_with_scale(
    st: &mut MascotState,
    ui: &mut Ui,
    anchor_bottom_center: Pos2,
    screen: Rect,
    sig: Signals,
    now: f64,
    svg_scale: f32,
    interactive: bool,
) {
    if interactive {
        paint_interactive_layer(st, ui.ctx(), anchor_bottom_center, screen, sig, now, svg_scale, ui.opacity());
    } else {
        paint_with_scale_inner(st, ui, anchor_bottom_center, screen, sig, now, svg_scale, false, false);
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_with_scale_inner(
    st: &mut MascotState,
    ui: &mut Ui,
    anchor_bottom_center: Pos2,
    screen: Rect,
    sig: Signals,
    now: f64,
    svg_scale: f32,
    interactive: bool,
    own_area: bool,
) {
    if interactive {
        st.tick(sig, now);
    }
    let dt = st.last_dt;

    let body_w = 200.0 * svg_scale;
    let body_h = 168.0 * svg_scale;
    let floor_origin = anchor_bottom_center;
    // Keep `hit_rect` strictly above `anchor_bottom_center.y - 0.5` so dock buttons below are NEVER intercepted.
    let hit_rect = Rect::from_min_max(
        pos2(floor_origin.x - body_w * 0.54, floor_origin.y - body_h),
        pos2(floor_origin.x + body_w * 0.54, floor_origin.y - 0.5),
    );

    // Cursor tracking + subtle idle micro-saccades.
    let pointer = if interactive { ui.input(|i| i.pointer.hover_pos()) } else { None };
    let (goal_x, goal_y) = if !interactive || st.active_action.is_some() {
        (0.0, 0.0)
    } else if let Some(p) = pointer {
        let center = hit_rect.center();
        let gx = ((p.x - center.x) / (screen.width().max(320.0) * 0.34)).clamp(-1.0, 1.0);
        let gy = ((p.y - center.y) / (screen.height().max(240.0) * 0.34)).clamp(-1.0, 1.0);
        (gx, gy)
    } else {
        (st.saccade_x, st.saccade_y)
    };
    let look_a = 1.0 - (-dt * 12.5).exp();
    st.look_x += (goal_x - st.look_x) * look_a;
    st.look_y += (goal_y - st.look_y) * look_a;

    // Gentle pounce reaction if cursor hovers close above Mochi while idle & not playing.
    if interactive
        && let Some(p) = pointer
        && !sig.playing
        && st.mood == Mood::Idle
        && st.active_action.is_none()
        && st.auto_idle
    {
        let dist = p.distance(hit_rect.center());
        if (34.0..=96.0).contains(&dist) && p.y < floor_origin.y {
            st.near_hover_secs += dt;
            if st.near_hover_secs > 1.4 && now - st.last_pounce_at > 18.0 {
                st.last_pounce_at = now;
                st.near_hover_secs = 0.0;
                st.trigger_action(CuteAction::Pounce, now, false);
            }
        } else {
            st.near_hover_secs = (st.near_hover_secs - dt * 1.2).max(0.0);
        }
    }

    // Interactive body click combo (1 = Pet, 2 = SparkleEyes, 3 = HeartEyes, 4+ = PuffUp).
    let hovered = if interactive {
        let resp = if own_area {
            ui.allocate_exact_size(hit_rect.size(), Sense::click()).1
        } else {
            ui.interact(hit_rect, ui.scope_id().with("mochi-neon-mascot"), Sense::click())
        }
        .on_hover_cursor(egui::CursorIcon::PointingHand);
        let h = resp.hovered();
        if h && !st.was_hovered {
            if matches!(st.mood, Mood::Sleep | Mood::DeepSleep) {
                st.wake(now, true);
            } else if st.speech_mode != SpeechMode::Off {
                let line = st.compose_contextual_line(st.mood, st.active_action.map(|(a, _)| a));
                st.speech_text = line;
            }
        }
        st.was_hovered = h;
        if resp.clicked() {
            st.on_click(now);
        }
        // Side-anchored right-click Appearance Picker: placed cleanly beside Mochi (LEFT or RIGHT)
        // so it NEVER covers Mochi while live-previewing Fur Skins & Eye Colors!
        let (anchor_pos, child_align, compact) = appearance_picker_placement(hit_rect, screen);
        let open_cmd = if resp.secondary_clicked() {
            Some(egui::SetOpenCommand::Toggle)
        } else if resp.clicked() {
            Some(egui::SetOpenCommand::Bool(false))
        } else {
            None
        };
        super::widgets::menu_popup(&resp)
            .open_memory(open_cmd)
            .anchor(egui::PopupAnchor::Position(anchor_pos))
            .align(egui::RectAlign {
                parent: egui::Align2::CENTER_CENTER,
                child: child_align,
            })
            .align_alternatives(&[])
            .gap(0.0)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                paint_appearance_picker_popup(ui, st, sig.song_accent, compact);
            });
        // Expand clip rect to `screen` AFTER allocating `hit_rect` so Mochi's ears, whiskers,
        // tail, props, particles, and speech bubble draw unclipped without growing Area hit bounds.
        if own_area {
            ui.set_clip_rect(screen);
        }
        h
    } else {
        false
    };

    let pose = compute_pose(st, now);
    // Step Cat Cursor physical eyelid blink engine (fast snap-close, elastic reopen, double & slow blinks, saccade reflex).
    let can_blink = matches!(
        pose.eyes,
        Eyes::Round | Eyes::KaraokeOpen | Eyes::Sad | Eyes::Glance
    );
    let calm_mood = matches!(st.mood, Mood::Idle | Mood::Chill | Mood::Sad | Mood::Loading);
    let mut blink_phys = st.blink;
    blink_phys.step(now, dt, can_blink, calm_mood, hovered, st.look_x, st.look_y, &mut || st.next_rand());
    st.blink = blink_phys;
    let blink_l = if can_blink { st.blink.lid_l.val } else { 0.0 };
    let blink_r = if can_blink { st.blink.lid_r.val } else { 0.0 };
    let blink_moving = st.blink.is_moving();

    let base_spec = mood_spec(st.mood);
    let spec = match sig.poster_rim {
        Some(poster) => poster_harmonized_spec(base_spec, poster),
        None => base_spec,
    };
    st.rig.step_with_gaze(
        &pose,
        spec,
        dt,
        st.look_x,
        st.look_y,
        st.ear_flick_l,
        st.ear_flick_r,
        st.blink.slow_env,
    );
    let rig = st.rig;

    let to_screen_raw = |sx: f32, sy: f32| -> Pos2 {
        pos2(floor_origin.x + (sx - 210.0) * svg_scale, floor_origin.y + (sy - 260.0) * svg_scale)
    };

    // Solve Mochi's 12-bone Forward Kinematics skeleton (`Root -> SpineLower -> SpineUpper -> Head -> Ears/Tail/Paws`).
    let skel = MochiSkeleton::from_rig(&rig);
    let to_body = |sx: f32, sy: f32| -> Pos2 {
        let p = skel.skin_body_point([sx, sy]);
        to_screen_raw(p[0], p[1])
    };
    let to_head = |sx: f32, sy: f32| -> Pos2 {
        let p = skel.head.skin([sx, sy]);
        to_screen_raw(p[0], p[1])
    };

    let painter = ui.painter();

    // 1. Delicate EDM bass pulse ring right on the dock's top border.
    if let Some(bf) = pose.bass_ring {
        let sx = 0.8 + 0.62 * bf;
        let sy = 0.65 + 0.65 * bf;
        let alpha = (1.0 - bf).powf(1.3) * 0.72;
        paint_ellipse_stroke(painter, to_screen_raw(210.0, 260.0), 94.0 * svg_scale * sx, 11.0 * svg_scale * sy, Stroke::new(1.5 * (1.0 - bf * 0.7), theme::with_alpha(rig.glow, alpha)));
    }

    // 2. Spatial sonic wave rings & Disco Ball + Volumetric Spotlight Beams (smoothly faded!).
    if rig.alpha_disco > 0.015 {
        let dp = pose.disco_phase.unwrap_or_else(|| (now * 0.55).fract() as f32);
        paint_disco_ball_and_beams(painter, &to_screen_raw, svg_scale, dp, now as f32, rig.alpha_disco);
    }
    if rig.alpha_sonic > 0.015 {
        let sp = pose.sonic_phase.unwrap_or_else(|| (now / 2.8).fract() as f32);
        for offset in [0.0f32, 0.5] {
            let f = (sp + offset).fract();
            let sc = 0.88 + 0.48 * f;
            let a = (1.0 - f).powf(1.2) * 0.65 * rig.alpha_sonic;
            paint_ellipse_stroke(
                painter,
                to_body(210.0, 185.0),
                116.0 * svg_scale * sc,
                96.0 * svg_scale * sc,
                Stroke::new(1.2, theme::with_alpha(rig.glow, a)),
            );
        }
    }

    // 3. Build plush club-tipped FK tail (`Tail0..Tail3`) + LBS-skinned body contour (with optional PuffUp spikes!).
    let tail_geom = build_tail_geometry_from_joints(&skel.tail_joints);
    let tail_perim_scr: Vec<Pos2> = tail_geom.perimeter_svg.iter().map(|&[x, y]| to_screen_raw(x, y)).collect();
    let (mut body_svg, inner_l_svg, inner_r_svg) = deformed_cat_body(0.0, 0.0);
    if pose.puff_amt > 0.01 {
        apply_puff_spikes(&mut body_svg, pose.puff_amt, now as f32);
    }
    let body_scr: Vec<Pos2> = body_svg.iter().map(|&[x, y]| to_body(x, y)).collect();

    // Optional back-layer story props beneath/behind Mochi's body!
    if let Some(wp) = pose.fx_waterfall_cry {
        paint_waterfall_puddle(painter, &to_screen_raw, svg_scale, wp, now as f32);
    }
    if let Some(p_soul) = pose.fx_soul_burn {
        paint_soul_burn_back(painter, &to_body, &to_screen_raw, svg_scale, p_soul, now as f32);
    }
    if let Some(p_rain) = pose.fx_rain_umbrella {
        paint_rain_umbrella_back(painter, &to_body, &to_screen_raw, svg_scale, p_rain, now as f32);
    }
    if let Some(p_sick) = pose.fx_sick_blanket {
        paint_sick_blanket_back(painter, &to_screen_raw, svg_scale, p_sick);
    }
    if let Some(p_bath) = pose.fx_bubble_bath {
        paint_bubble_bath_back(painter, &to_screen_raw, svg_scale, p_bath, now as f32);
    }
    if let Some(p_wc) = pose.fx_toilet_time {
        paint_toilet_time_back(painter, &to_screen_raw, svg_scale, p_wc);
    }
    if let Some(p_fb) = pose.fx_fishbowl {
        paint_fishbowl_back(painter, &to_screen_raw, svg_scale, p_fb);
    }
    if let Some(p_dr) = pose.fx_play_drums {
        paint_play_drums_back(painter, &to_screen_raw, svg_scale, p_dr, st.beat_phase as f32, now as f32);
    }

    let fur = st.fur_skin;
    ACTIVE_FUR.with(|c| c.set(fur));
    let is_light_fur = !matches!(fur, FurSkin::Black | FurSkin::Tuxedo);

    // Layer A: Separated plush tail behind Mochi's right hip (soft halo -> breed-colored fur fill -> crisp outline).
    paint_gradient_open_stroke_oriented(painter, &tail_geom.perimeter_svg, &tail_perim_scr, &rig.rim, 1.0, 9.5 * svg_scale, 0.24);
    paint_tail_capsule_mesh(painter, &tail_geom, &to_screen_raw, fur);
    if is_light_fur {
        painter.add(egui::Shape::line(tail_perim_scr.clone(), Stroke::new((3.4 * svg_scale).max(1.3), theme::with_alpha(hex(0x231B24), 0.90))));
        paint_gradient_open_stroke_oriented(painter, &tail_geom.perimeter_svg, &tail_perim_scr, &rig.rim, 1.0, 1.6 * svg_scale, 0.45);
    } else {
        paint_gradient_open_stroke_oriented(painter, &tail_geom.perimeter_svg, &tail_perim_scr, &rig.rim, 1.0, 3.4 * svg_scale, 0.94);
        painter.add(egui::Shape::line(tail_perim_scr, Stroke::new((1.2 * svg_scale).max(0.7), theme::with_alpha(hex(0xF4ECFF), 0.72))));
    }

    // Layer A2: BOTH left & right delicate pure-white tapered whiskers emerge cleanly from BEHIND Mochi's body!
    let (wx, wy) = (st.look_x * 3.4, st.look_y * 2.4);
    let w_left = [
        ([120.0, 182.0], [100.0, 181.0], [76.0, 186.0]),
        ([117.0, 191.0], [98.0, 193.0], [76.0, 201.0]),
        ([120.0, 200.0], [103.0, 205.0], [86.0, 215.0]),
    ];
    let w_right = [
        ([286.0, 146.0], [305.0, 135.0], [326.0, 125.0]),
        ([292.0, 154.0], [313.0, 148.0], [334.0, 146.0]),
        ([296.0, 162.0], [317.0, 160.0], [338.0, 163.0]),
    ];
    let ui_scale = (svg_scale / 0.285).clamp(0.35, 2.0);
    for (p0, p1, p2) in w_left.into_iter().chain(w_right) {
        let mut pts = vec![p0];
        quad(p0, p1, p2, 8, &mut pts);
        let scr: Vec<Pos2> = pts.iter().map(|&[x, y]| to_head(x + wx, y + wy)).collect();
        paint_tapered_whisker(painter, &scr, ui_scale);
    }

    // Layer B: Mochi's full unbroken LBS-skinned body in front (halo -> 4-ring fur mesh -> fur markings -> inner ears -> COMPLETE rim).
    paint_gradient_closed_stroke_oriented(painter, &body_svg, &body_scr, &rig.rim, 1.0, 10.5 * svg_scale, 0.24);

    // Smooth 4-ring LBS-skinned GPU mesh supporting pitch-black neon belly bleed & all 7 cat-coat fur skins!
    {
        let mut mesh = egui::Mesh::default();
        let center_scr = to_body(210.0, 195.0);
        let center_col = sample_fur_body_color(fur, &rig.belly, &rig.rim, 210.0, 195.0);
        mesh.vertices.push(egui::epaint::Vertex { pos: center_scr, uv: Pos2::ZERO, color: center_col });
        let n = body_svg.len();
        for ring_s in [0.38f32, 0.70] {
            for &[x, y] in &body_svg {
                let mx = 210.0 + (x - 210.0) * ring_s;
                let my = 195.0 + (y - 195.0) * ring_s;
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: to_body(mx, my),
                    uv: Pos2::ZERO,
                    color: sample_fur_body_color(fur, &rig.belly, &rig.rim, mx, my),
                });
            }
        }
        for (&[x, y], &pos) in body_svg.iter().zip(body_scr.iter()) {
            mesh.vertices.push(egui::epaint::Vertex {
                pos,
                uv: Pos2::ZERO,
                color: sample_fur_body_color(fur, &rig.belly, &rig.rim, x, y),
            });
        }
        let n_u32 = n as u32;
        for i in 0..n_u32 {
            let next = (i + 1) % n_u32;
            let r1_0 = 1 + i;
            let r1_1 = 1 + next;
            let r2_0 = 1 + n_u32 + i;
            let r2_1 = 1 + n_u32 + next;
            let o0 = 1 + n_u32 * 2 + i;
            let o1 = 1 + n_u32 * 2 + next;
            mesh.indices.extend_from_slice(&[0, r1_0, r1_1]);
            mesh.indices.extend_from_slice(&[r1_0, r2_0, r2_1, r1_0, r2_1, r1_1]);
            mesh.indices.extend_from_slice(&[r2_0, o0, o1, r2_0, o1, r2_1]);
        }
        painter.add(egui::Shape::mesh(mesh));
    }

    // Breed-specific skinned fur markings (Tabby stripes, Tuxedo/GreyWhite bib & mittens, Calico spots, Siamese paws).
    paint_fur_markings(painter, fur, &to_body, &to_head, svg_scale);

    // Soft articulated inner ears skinned smoothly to `EarL` & `EarR` bones (base follows Head, tip follows Ear).
    let ear_col = if is_light_fur && fur != FurSkin::Siamese {
        theme::with_alpha(hex(0xF597BA), 0.62)
    } else {
        theme::with_alpha(hex(0xFFB7E4), 0.36)
    };
    let inner_l_scr = vec![
        { let p = skel.skin_inner_ear_l(inner_l_svg[0], 0.18); to_screen_raw(p[0], p[1]) },
        { let p = skel.skin_inner_ear_l(inner_l_svg[1], 0.94); to_screen_raw(p[0], p[1]) },
        { let p = skel.skin_inner_ear_l(inner_l_svg[2], 0.24); to_screen_raw(p[0], p[1]) },
    ];
    let inner_r_scr = vec![
        { let p = skel.skin_inner_ear_r(inner_r_svg[0], 0.24); to_screen_raw(p[0], p[1]) },
        { let p = skel.skin_inner_ear_r(inner_r_svg[1], 0.94); to_screen_raw(p[0], p[1]) },
        { let p = skel.skin_inner_ear_r(inner_r_svg[2], 0.18); to_screen_raw(p[0], p[1]) },
    ];
    painter.add(egui::Shape::convex_polygon(inner_l_scr, ear_col, Stroke::NONE));
    painter.add(egui::Shape::convex_polygon(inner_r_scr, ear_col, Stroke::NONE));

    // Complete unbroken body rim: luminous neon outline on dark fur, crisp sticker contour + soft neon kiss on light fur!
    if is_light_fur {
        paint_gradient_closed_stroke_oriented(painter, &body_svg, &body_scr, &rig.rim, 1.0, 4.6 * svg_scale, 0.55);
        painter.add(egui::Shape::closed_line(
            body_scr.clone(),
            Stroke::new((2.8 * svg_scale).max(1.2), theme::with_alpha(hex(0x231B24), 0.90)),
        ));
    } else {
        paint_gradient_closed_stroke_oriented(painter, &body_svg, &body_scr, &rig.rim, 1.0, 3.8 * svg_scale, 0.96);
        painter.add(egui::Shape::closed_line(
            body_scr.clone(),
            Stroke::new((1.3 * svg_scale).max(0.75), theme::with_alpha(hex(0xF4ECFF), 0.75)),
        ));
    }

    // Loading rim shimmer sweep.
    if let Some(sh) = pose.loading_shimmer {
        let n = body_scr.len();
        let start = (sh * n as f32) as usize % n;
        let seg_len = (n / 6).max(4);
        let shimmer_pts: Vec<Pos2> = (0..seg_len).map(|k| body_scr[(start + k) % n]).collect();
        painter.add(egui::Shape::line(shimmer_pts, Stroke::new(4.2 * svg_scale, theme::with_alpha(Color32::WHITE, 0.92))));
    }

    // 5. Face layer bound directly to the `Head` bone (smooth cursor tracking + Cat Cursor physical blinking!).
    let strength = if matches!(st.mood, Mood::Sleep | Mood::DeepSleep) { 1.8 } else { 6.6 };
    let (fx, fy) = (st.look_x * strength, st.look_y * strength * 0.65);
    let to_face = |sx: f32, sy: f32| to_head(sx + fx, sy + fy);

    if rig.alpha_blush > 0.015 {
        let blush_col = theme::with_alpha(hex(0xF396D8), 0.72 * rig.alpha_blush);
        paint_ellipse_filled(painter, to_face(143.0, 183.0), 10.5 * svg_scale, 5.4 * svg_scale, blush_col);
        paint_ellipse_filled(painter, to_face(271.0, 167.0), 10.5 * svg_scale, 5.4 * svg_scale, blush_col);
    }

    let gaze_screen = vec2(st.look_x, st.look_y);
    let eye_glow = rig.glow;
    let song_eye_target = sig.song_accent.unwrap_or(hex(0xFFD046));
    let eye_lerp_a = (1.0 - (-dt * 5.5).exp()).clamp(0.0, 1.0);
    st.song_eye_color = theme::lerp_color(st.song_eye_color, song_eye_target, eye_lerp_a);
    let resolved_song_eye = if sig.song_accent.is_some() { Some(st.song_eye_color) } else { None };
    paint_eyes(painter, &to_face, svg_scale, pose.eyes, st.eye_color, fur, resolved_song_eye, blink_l, blink_r, gaze_screen, eye_glow, now as f32);
    paint_mouth(painter, &to_face, svg_scale, pose.mouth, fur, now as f32);

    // Deep sleep translucent breathing bubble (fades smoothly in/out).
    if rig.alpha_sleep_bubble > 0.015 {
        let sb = rig.sleep_bubble;
        let a = rig.alpha_sleep_bubble;
        let r = (10.5 * (0.55 + 0.73 * sb)) * svg_scale;
        let bc = to_face(222.0, 171.0);
        painter.circle_filled(bc, r, theme::with_alpha(hex(0xB98BFF), (0.28 + 0.14 * sb) * a));
        painter.circle_stroke(bc, r, Stroke::new(1.0, theme::with_alpha(hex(0xC49BFF), 0.78 * a)));
        painter.circle_filled(bc + vec2(-r * 0.3, -r * 0.3), (r * 0.28).max(0.8), theme::with_alpha(Color32::WHITE, 0.75 * a));
    }

    // 6. Accessories: Neon Headphones (`Head` bone), Mini Vinyl Deck (`Root`), Action Paws (`SpineUpper` bone), Karaoke Mic.
    if rig.alpha_headphones > 0.015 {
        let a = rig.alpha_headphones;
        let mut arc = vec![[118.0, 178.0]];
        cubic([118.0, 178.0], [118.0, 96.0], [286.0, 78.0], [298.0, 158.0], 18, &mut arc);
        let scr: Vec<Pos2> = arc.iter().map(|&[x, y]| to_head(x, y)).collect();
        painter.add(egui::Shape::line(scr.clone(), Stroke::new(6.0 * svg_scale, theme::with_alpha(rig.glow, 0.45 * a))));
        painter.add(egui::Shape::line(scr.clone(), Stroke::new(3.6 * svg_scale, theme::with_alpha(rig.rim[2], a))));
        painter.add(egui::Shape::line(scr, Stroke::new(1.1, theme::with_alpha(Color32::WHITE, a))));
        for (cx, cy, col) in [(112.0, 180.0, rig.rim[1]), (297.0, 160.0, rig.rim[3])] {
            let cup = Rect::from_center_size(to_head(cx, cy), vec2(18.0 * svg_scale, 36.0 * svg_scale));
            painter.rect_filled(cup, 9.0 * svg_scale, theme::with_alpha(hex(0x07091C), a));
            painter.rect_stroke(cup, 9.0 * svg_scale, Stroke::new(1.5, theme::with_alpha(col, a)), StrokeKind::Middle);
        }
    }

    if rig.alpha_vinyl > 0.015 {
        paint_dj_turntable(painter, &to_screen_raw, svg_scale, st.beat_phase as f32, now as f32, rig.alpha_vinyl);
    }

    if rig.alpha_paw_l > 0.015 {
        let (_, _, sy) = rig.paw_l;
        let (pfill, prim, ppad) = fur.paw_colors(rig.rim[1], hex(0xF4ECFF));
        paint_paw_colored(painter, to_screen_raw(skel.paw_l[0], skel.paw_l[1]), svg_scale, sy, pfill, prim, ppad, rig.alpha_paw_l);
    }
    if rig.alpha_paw_r > 0.015 {
        let (_, _, sy) = rig.paw_r;
        let (pfill, prim, ppad) = fur.paw_colors(rig.rim[4], hex(0xF4ECFF));
        paint_paw_colored(painter, to_screen_raw(skel.paw_r[0], skel.paw_r[1]), svg_scale, sy, pfill, prim, ppad, rig.alpha_paw_r);
    }
    if rig.alpha_paw_wash > 0.015 {
        let (dx, dy) = rig.paw_wash;
        let (pfill, prim, ppad) = fur.paw_colors(rig.rim[3], hex(0xFFB7E4));
        paint_paw_colored(painter, to_head(162.0 + dx, 186.0 + dy), svg_scale * 0.9, 1.0, pfill, prim, ppad, rig.alpha_paw_wash);
    }
    if rig.alpha_karaoke > 0.015 {
        let kp = pose.karaoke_phase.unwrap_or_else(|| (now * 0.85).fract() as f32);
        paint_karaoke_mic(painter, &to_body, svg_scale, kp, now as f32, rig.alpha_karaoke);
    }

    // 6b. Interactive Story Props (all v1.5.13 + v1.5.14 contextual & playful props).
    if let Some(el) = pose.fx_lightstick {
        paint_lightsticks(painter, &to_body, svg_scale, el);
    }
    if let Some(p_cup) = pose.fx_push_cup {
        paint_push_cup(painter, &to_screen_raw, svg_scale, p_cup);
    }
    if let Some(p_box) = pose.fx_cardboard_box {
        paint_cardboard_box(painter, &to_screen_raw, svg_scale, p_box);
    }
    if let Some(p_yarn) = pose.fx_yarn_ball {
        paint_yarn_ball(painter, &to_body, svg_scale, p_yarn, now as f32);
    }
    if let Some(p_tp) = pose.fx_toilet_paper {
        paint_toilet_paper_wrap(painter, &to_body, &to_screen_raw, svg_scale, p_tp);
    }
    if let Some(p_wf) = pose.fx_waterfall_cry {
        paint_waterfall_streams(painter, &to_face, &to_screen_raw, svg_scale, p_wf, now as f32);
    }
    if let Some(p_pz) = pose.fx_eat_pizza {
        paint_eat_pizza(painter, &to_body, svg_scale, p_pz, now as f32);
    }
    if let Some(p_xmas) = pose.fx_christmas_tree {
        paint_christmas_tree(painter, &to_body, &to_head, svg_scale, p_xmas, now as f32);
    }
    if let Some(p_scarf) = pose.fx_cozy_scarf {
        paint_cozy_scarf(painter, &to_body, svg_scale, p_scarf, now as f32);
    }
    if let Some(p_knife) = pose.fx_hold_knife {
        paint_hold_knife(painter, &to_body, svg_scale, p_knife, now as f32);
    }
    if let Some(p_rain) = pose.fx_rain_umbrella {
        paint_rain_umbrella_front(painter, &to_body, &to_screen_raw, svg_scale, p_rain, now as f32);
    }
    if let Some(p_conf) = pose.fx_confused {
        paint_confused_fx(painter, &to_head, &to_screen_raw, svg_scale, p_conf, now as f32);
    }
    if let Some(p_bat) = pose.fx_low_battery {
        paint_low_battery_fx(painter, &to_body, &to_face, &to_screen_raw, svg_scale, p_bat, now as f32);
    }
    if let Some(p_sick) = pose.fx_sick_blanket {
        paint_sick_blanket_front(painter, &to_body, &to_screen_raw, svg_scale, p_sick, now as f32);
    }
    if let Some(p_bath) = pose.fx_bubble_bath {
        paint_bubble_bath_front(painter, &to_head, &to_screen_raw, svg_scale, p_bath, now as f32);
    }
    if let Some(p_wc) = pose.fx_toilet_time {
        paint_toilet_time_front(painter, &to_body, &to_screen_raw, svg_scale, p_wc, now as f32);
    }
    if let Some(p_fb) = pose.fx_fishbowl {
        paint_fishbowl_front(painter, &to_body, &to_screen_raw, svg_scale, p_fb, now as f32);
    }
    if let Some(p_gt) = pose.fx_play_guitar {
        paint_play_guitar(painter, &to_body, svg_scale, p_gt, st.beat_phase as f32, now as f32);
    }
    if let Some(p_pn) = pose.fx_play_piano {
        paint_play_piano(painter, &to_body, &to_screen_raw, svg_scale, p_pn, st.beat_phase as f32, now as f32);
    }
    if let Some(p_dr) = pose.fx_play_drums {
        paint_play_drums_front(painter, &to_body, &to_screen_raw, svg_scale, p_dr, st.beat_phase as f32, now as f32);
    }
    if let Some(p_tr) = pose.fx_play_trumpet {
        paint_play_trumpet(painter, &to_body, &to_head, svg_scale, p_tr, st.beat_phase as f32, now as f32);
    }

    // Optional live 12-bone skeleton visualizer.
    if st.show_bones {
        paint_skeleton_overlay(painter, &skel, &to_screen_raw);
    }

    // 7. Action & Mood FX overlays.
    if let Some(ef) = pose.fx_ear_arcs {
        let a = (ef * PI).sin() * 0.92;
        let off = ef * 7.0;
        let mut a1 = vec![[271.0 + off, 95.0 - off]];
        quad([271.0 + off, 95.0 - off], [281.0 + off, 101.0 - off], [279.0 + off, 112.0 - off], 6, &mut a1);
        painter.add(egui::Shape::line(a1.iter().map(|&[x, y]| to_body(x, y)).collect(), Stroke::new(1.5, theme::with_alpha(hex(0x94B8FF), a))));
    }
    if let Some(gf) = pose.fx_grumpy {
        let a = 0.6 + 0.4 * (gf * TAU).sin().abs();
        let c = to_body(274.0, 102.0);
        let s = 3.5;
        let st_g = Stroke::new(1.3, theme::with_alpha(hex(0xFFA6D6), a));
        painter.line_segment([c + vec2(-s, -s), c + vec2(-0.8, -0.8)], st_g);
        painter.line_segment([c + vec2(s, -s), c + vec2(0.8, -0.8)], st_g);
        painter.line_segment([c + vec2(-s, s), c + vec2(-0.8, 0.8)], st_g);
        painter.line_segment([c + vec2(s, s), c + vec2(0.8, 0.8)], st_g);
    }
    if let Some(stf) = pose.fx_startled {
        let a = if stf < 0.2 { stf / 0.2 } else { (1.0 - (stf - 0.2) / 0.8).max(0.0) };
        painter.text(to_body(210.0, 74.0 - stf * 10.0), egui::Align2::CENTER_CENTER, "!", theme::bold(15.0), theme::with_alpha(Color32::WHITE, a));
    }

    // 8. Cat Cursor Rhythmic Sleep `z z z` Animation + Unified Floating Particles (`MEOW!`, `♪ ♫ ♥ ✦` & teardrops).
    //    All floating particles share the same random big/small sizing, gentle sway, crisp clear peak, and smooth fade-out.
    if st.active_action.is_none() && matches!(st.mood, Mood::Sleep | Mood::DeepSleep) {
        paint_sleep_zzz(painter, to_body(252.0, 134.0), now, st.mood == Mood::DeepSleep, ui_scale);
    }
    for p in &st.particles {
        if now < p.born {
            continue;
        }
        let f = ((now - p.born) / p.lifetime).clamp(0.0, 1.0) as f32;
        // Crisp clear peak (`0.10..0.38` at 100% alpha), then smooth graceful fade-out (`0.38..1.00`).
        let alpha = if f < 0.10 {
            theme::smootherstep(f / 0.10)
        } else if f < 0.38 {
            1.0
        } else {
            1.0 - theme::smootherstep((f - 0.38) / 0.62)
        };
        if alpha <= 0.01 {
            continue;
        }
        if p.teardrop {
            let px = hit_rect.left() + p.x_norm * hit_rect.width() + p.dx_end * 0.25 * ui_scale * f;
            let py = hit_rect.top() + p.y_norm * hit_rect.height() + 18.0 * ui_scale * f * f;
            painter.circle_filled(pos2(px, py), (p.size_px * 0.52 * ui_scale).clamp(1.0, 2.8), theme::with_alpha(p.color, alpha * 0.92));
        } else {
            let sway = (f * TAU * 0.85 + p.sway_phase).sin() * p.sway_amp * ui_scale * f;
            let px = hit_rect.left() + p.x_norm * hit_rect.width() + p.dx_end * ui_scale * f + sway;
            let py = hit_rect.top() + p.y_norm * hit_rect.height() - p.rise_px * ui_scale * (1.0 - (1.0 - f).powi(2));
            let pos = pos2(px, py);
            let font_sz = (p.size_px * ui_scale).max(6.5);
            if p.text == "MEOW!" {
                let font = theme::bold(font_sz);
                let shadow = Color32::from_rgba_unmultiplied(12, 10, 28, (185.0 * alpha) as u8);
                painter.text(pos + vec2(0.0, (1.0 * ui_scale).max(0.5)), egui::Align2::CENTER_CENTER, p.text, font.clone(), shadow);
                painter.text(pos, egui::Align2::CENTER_CENTER, p.text, font, theme::with_alpha(p.color, alpha));
            } else {
                painter.text(pos, egui::Align2::CENTER_CENTER, p.text, theme::semibold(font_sz), theme::with_alpha(p.color, alpha));
            }
        }
    }

    // 9. Cat Cursor Hand-Drawn Comic Speech Bubble (skipped in clean transparent branding export mode).
    if !interactive {
        return;
    }
    let show_bubble = st.speech_mode != SpeechMode::Off
        && (hovered || now < st.speech_until)
        && !st.speech_text.is_empty();
    let bubble_tgt = if show_bubble { 1.0 } else { 0.0 };
    st.bubble_spring.step(bubble_tgt, 22.0, 0.60, dt.clamp(0.001, 0.05));
    if !show_bubble && st.bubble_spring.val < 0.008 && st.bubble_spring.vel.abs() < 0.02 {
        st.bubble_spring.snap(0.0);
    }
    let bubble_s = st.bubble_spring.val.clamp(0.0, 1.15);
    let bubble_moving = (bubble_tgt - st.bubble_spring.val).abs() > 0.01 || st.bubble_spring.vel.abs() > 0.03;
    if bubble_s > 0.02 && !st.speech_text.is_empty() {
        paint_cat_cursor_bubble(ui, &st.speech_text, floor_origin.x, hit_rect.top(), screen, bubble_s, ui_scale, show_bubble, now);
    }

    // 10. Cool-running, fluid repaint pacing (60 FPS during active transitions/actions/bubble pop,
    //     30 FPS during playback, Sleep `z z z`, or live comic bubble boil, 10 FPS paused Idle).
    let focused = ui.input(|i| i.focused);
    let p = crate::fullscreen::power_state();
    let constrained = p.low_power_mode || p.thermal_high;
    let sleeping = matches!(st.mood, Mood::Sleep | Mood::DeepSleep);
    if !focused && !sig.playing && !sleeping && st.active_action.is_none() && !show_bubble && !bubble_moving && !blink_moving && !rig.settling && st.particles.is_empty() {
        super::pace::repaint_after(ui.ctx(), std::time::Duration::from_millis(1000));
    } else if rig.settling || st.active_action.is_some() || hovered || bubble_moving || blink_moving {
        let ms = if !focused { 42 } else if constrained { 33 } else { 16 };
        super::pace::repaint_after(ui.ctx(), std::time::Duration::from_millis(ms));
    } else if sig.playing || sleeping || show_bubble || !st.particles.is_empty() {
        let ms = if !focused { 66 } else if constrained { 50 } else { 33 };
        super::pace::repaint_after(ui.ctx(), std::time::Duration::from_millis(ms));
    } else {
        let ms = if constrained { 160 } else { 100 };
        super::pace::repaint_after(ui.ctx(), std::time::Duration::from_millis(ms));
    }
}

/// Cat Cursor style live 12-bone skeleton visualizer (`Root -> SpineLower -> SpineUpper -> Head
/// -> EarL/EarR`, `SpineLower -> Tail0..3`, `SpineUpper -> PawL/PawR`).
fn paint_skeleton_overlay(
    painter: &egui::Painter,
    skel: &MochiSkeleton,
    to_screen_raw: &impl Fn(f32, f32) -> Pos2,
) {
    let draw_bone = |a: [f32; 2], b: [f32; 2], col: Color32| {
        let pa = to_screen_raw(a[0], a[1]);
        let pb = to_screen_raw(b[0], b[1]);
        let d = pb - pa;
        let len = d.length().max(1e-3);
        let dir = d / len;
        let perp = vec2(-dir.y, dir.x);
        let mid = pa + dir * (len * 0.28);
        let w = (len * 0.16).clamp(1.6, 3.6);
        let diamond = vec![pa, mid + perp * w, pb, mid - perp * w];
        painter.add(egui::Shape::convex_polygon(diamond.clone(), theme::with_alpha(col, 0.24), Stroke::NONE));
        painter.add(egui::Shape::closed_line(diamond, Stroke::new(1.05, theme::with_alpha(col, 0.90))));
        painter.circle_filled(pa, 2.0, Color32::WHITE);
        painter.circle_stroke(pa, 2.0, Stroke::new(0.85, col));
    };

    let spine_col = hex(0x6EE7FF);
    let ear_col = hex(0xF396D8);
    let tail_col = hex(0xC49BFF);
    let paw_col = hex(0x94B8FF);

    draw_bone(skel.root.pos, skel.spine_lo.pos, spine_col);
    draw_bone(skel.spine_lo.pos, skel.spine_hi.pos, spine_col);
    draw_bone(skel.spine_hi.pos, skel.head.pos, spine_col);
    draw_bone(skel.head.pos, skel.ear_l.pos, ear_col);
    draw_bone(skel.ear_l.pos, skel.ear_l_tip, ear_col);
    draw_bone(skel.head.pos, skel.ear_r.pos, ear_col);
    draw_bone(skel.ear_r.pos, skel.ear_r_tip, ear_col);
    for i in 0..4 {
        draw_bone(skel.tail_joints[i], skel.tail_joints[i + 1], tail_col);
    }
    draw_bone(skel.spine_hi.pos, skel.paw_l, paw_col);
    draw_bone(skel.spine_hi.pos, skel.paw_r, paw_col);

    for tip in [skel.ear_l_tip, skel.ear_r_tip, skel.tail_joints[4], skel.paw_l, skel.paw_r] {
        painter.circle_filled(to_screen_raw(tip[0], tip[1]), 1.8, Color32::WHITE);
    }
}

/// Cat Cursor's signature sleeping `z z z`: 3 rhythmically staggered rounded-cap vector `Z` glyphs
/// growing smoothly from tiny `z` to bold `Z` along a gentle diagonal S-drift with playful tilt.
fn paint_sleep_zzz(painter: &egui::Painter, origin: Pos2, now: f64, deep: bool, k: f32) {
    let period = if deep { 3.35 } else { 2.65 };
    for idx in 0..3 {
        let f = ((now / period) + idx as f64 / 3.0).fract() as f32;
        let alpha = if f < 0.16 {
            theme::smootherstep(f / 0.16)
        } else if f > 0.72 {
            theme::smootherstep((1.0 - f) / 0.28)
        } else {
            1.0
        };
        if alpha <= 0.015 {
            continue;
        }
        let cx = origin.x + (3.0 + 21.0 * f + (f * TAU).sin() * 3.0) * k;
        let cy = origin.y - (3.0 + 35.0 * f.powf(0.86)) * k;
        let hw = (2.3 + 3.4 * f) * k;
        let hh = (2.7 + 4.0 * f) * k;
        let tilt = (-14.0 + 26.0 * (f * PI).sin()).to_radians();
        let (st, ct) = tilt.sin_cos();
        let rot = |lx: f32, ly: f32| pos2(cx + lx * ct - ly * st, cy + lx * st + ly * ct);
        let pts = [rot(-hw, -hh), rot(hw, -hh), rot(-hw, hh), rot(hw, hh)];

        let core_w = ((1.45 + 1.05 * f) * k).max(0.85);
        let outline_w = core_w + (2.6 * k).max(1.2);
        let outline_col = Color32::from_rgba_unmultiplied(12, 15, 36, (218.0 * alpha) as u8);
        let core_col = theme::with_alpha(theme::lerp_color(hex(0xD8C2FF), Color32::WHITE, f), alpha);

        // Pass 1: Rounded dark sticker outline + round corner/end caps.
        for seg in pts.windows(2) {
            painter.line_segment([seg[0], seg[1]], Stroke::new(outline_w, outline_col));
        }
        for &pt in &pts {
            painter.circle_filled(pt, outline_w * 0.5, outline_col);
        }
        // Pass 2: Crisp bright rounded vector `Z` stroke + round corner/end caps.
        for seg in pts.windows(2) {
            painter.line_segment([seg[0], seg[1]], Stroke::new(core_w, core_col));
        }
        for &pt in &pts {
            painter.circle_filled(pt, core_w * 0.5, core_col);
        }
    }
}

/// Sample points around a hand-drawn organic comic oval / squircle with subtle ~7 Hz cartoon boil.
#[allow(clippy::too_many_arguments)]
fn sample_hand_drawn_oval(
    center: Pos2,
    rx: f32,
    ry: f32,
    px_pow: f32,
    py_pow: f32,
    tilt_rad: f32,
    boil_phase: f32,
    seed: f32,
    steps: usize,
) -> Vec<(f32, Pos2)> {
    let (st, ct) = tilt_rad.sin_cos();
    let mut out = Vec::with_capacity(steps);
    for i in 0..steps {
        let th = (i as f32 / steps as f32) * TAU;
        let ca = th.cos();
        let sa = th.sin();
        let sx = ca.signum() * ca.abs().powf(px_pow);
        let sy = sa.signum() * sa.abs().powf(py_pow);
        // Subtle hand-inked irregularity + gentle 7 Hz cartoon line boil.
        let hand = 1.0
            + 0.026 * (2.0 * th - 0.55 + seed).sin()
            + 0.016 * (3.0 * th + 0.85 - seed * 0.7).cos()
            + 0.009 * (4.0 * th + boil_phase).sin();
        let lx = sx * rx * hand;
        let ly = sy * ry * hand;
        let p = pos2(center.x + lx * ct - ly * st, center.y + lx * st + ly * ct);
        out.push((th, p));
    }
    out
}

/// Fill a closed polygon cleanly around its center as a GPU triangle fan.
fn paint_center_fan(painter: &egui::Painter, center: Pos2, ring: &[Pos2], color: Color32) {
    if ring.len() < 3 {
        return;
    }
    let mut mesh = egui::Mesh::default();
    mesh.vertices.push(egui::epaint::Vertex { pos: center, uv: Pos2::ZERO, color });
    for &p in ring {
        mesh.vertices.push(egui::epaint::Vertex { pos: p, uv: Pos2::ZERO, color });
    }
    let n = ring.len() as u32;
    for i in 0..n {
        let next = (i + 1) % n;
        mesh.indices.extend_from_slice(&[0, 1 + i, 1 + next]);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Render one hand-drawn Cat Cursor thought dot (`o` or `O`) with white sticker border,
/// crisp white interior, and variable-width bold black hand-inked outline.
#[allow(clippy::too_many_arguments)]
fn paint_hand_drawn_dot(
    painter: &egui::Painter,
    center: Pos2,
    rx: f32,
    ry: f32,
    scale: f32,
    ui_scale: f32,
    alpha: f32,
    boil_phase: f32,
    seed: f32,
) {
    if scale <= 0.06 || alpha <= 0.015 {
        return;
    }
    let s = scale * ui_scale;
    let srx = rx * s;
    let sry = ry * s;
    let sh_off = vec2(0.0, 2.0 * s);
    let sticker_pad = (2.6 * s).max(1.1);
    let outer_pts: Vec<Pos2> = sample_hand_drawn_oval(center, srx + sticker_pad, sry + sticker_pad, 1.0, 1.0, -0.08, boil_phase, seed, 16)
        .into_iter()
        .map(|(_, p)| p)
        .collect();
    let shadow_pts: Vec<Pos2> = outer_pts.iter().map(|&p| p + sh_off).collect();
    let shadow_col = Color32::from_rgba_unmultiplied(6, 8, 18, (44.0 * alpha) as u8);
    let sticker_white = Color32::from_rgba_unmultiplied(255, 255, 255, (248.0 * alpha) as u8);
    let ink_col = Color32::from_rgba_unmultiplied(11, 13, 20, (252.0 * alpha) as u8);

    // 1. Soft drop shadow + white outer sticker halo
    paint_center_fan(painter, center + sh_off, &shadow_pts, shadow_col);
    paint_center_fan(painter, center, &outer_pts, sticker_white);

    // 2. Bold hand-drawn black brush ring with slight pressure variation
    let ring = sample_hand_drawn_oval(center, srx, sry, 1.0, 1.0, -0.08, boil_phase, seed, 18);
    let n = ring.len();
    for i in 0..n {
        let j = (i + 1) % n;
        let th = ring[i].0;
        let w = ((1.85 + 0.65 * (0.5 + 0.5 * (th - 0.7 + seed).sin())) * s).max(0.8);
        painter.line_segment([ring[i].1, ring[j].1], Stroke::new(w, ink_col));
        painter.circle_filled(ring[i].1, (w * 0.48).max(0.4), ink_col);
    }
    // Tiny top-left sketchy double-ink overlap
    let mut ov = Vec::with_capacity(6);
    for k in 0..=5 {
        let th = -2.45 + (k as f32 / 5.0) * 1.1;
        let pad = 0.75 * s * (1.0 - k as f32 / 5.0);
        ov.push(pos2(center.x + th.cos() * (srx + pad), center.y + th.sin() * (sry + pad)));
    }
    painter.add(egui::Shape::line(ov, Stroke::new((1.25 * s).max(0.6), ink_col)));
}

/// Cat Cursor's iconic hand-drawn comic speech/thought bubble:
/// - Organic sketchy white oval with bold variable-width black marker outline, top-left overlapping
///   pen stroke, and crisp white outer sticker border (pops cleanly over dark Muziz backdrops).
/// - Two rising hand-drawn circles (`o` then `O`) floating up from Mochi's head into the bubble.
/// - Staggered comic pop-in (`dot1` -> `dot2` -> `main oval`), ~7 Hz cartoon line boil while shown,
///   and smooth shrink + float-up fade-out when closing. Scales cleanly via `ui_scale` (`0.5` on Mini View).
#[allow(clippy::too_many_arguments)]
fn paint_cat_cursor_bubble(
    ui: &mut Ui,
    text: &str,
    anchor_x: f32,
    head_top_y: f32,
    screen: Rect,
    spring_val: f32,
    ui_scale: f32,
    showing: bool,
    now: f64,
) {
    let k = ui_scale.clamp(0.35, 2.0);
    let base_alpha = spring_val.clamp(0.0, 1.0);
    // Compute staggered scales on enter (`o` -> `O` -> main bubble) and unified shrink+float fade on exit.
    let (s_dot1, s_dot2, s_main, a_dot1, a_dot2, a_main, exit_rise) = if showing {
        let d1 = (spring_val * 1.48).clamp(0.0, 1.12);
        let d2 = ((spring_val - 0.12) * 1.38).clamp(0.0, 1.12);
        let dm = ((spring_val - 0.22) * 1.32).clamp(0.0, 1.14);
        (
            d1,
            d2,
            0.76 + 0.24 * dm,
            d1.clamp(0.0, 1.0),
            d2.clamp(0.0, 1.0),
            dm.clamp(0.0, 1.0),
            0.0f32,
        )
    } else {
        let shrink = 0.84 + 0.16 * base_alpha;
        let rise = (1.0 - base_alpha) * 5.5 * k;
        (shrink, shrink, shrink, base_alpha, base_alpha, base_alpha, rise)
    };

    let ink = Color32::from_rgba_unmultiplied(11, 13, 20, (252.0 * a_main) as u8);
    // Keep miniature Mini View comic text super crisp (~7.6pt at 0.5x -> ~15px on Retina, ~half bubble size!)
    let font_sz = (12.0 * k).max(7.6);
    let galley = ui.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), theme::bold(font_sz), ink));
    let painter = ui.painter();

    let tw = galley.size().x;
    let th = galley.size().y;
    let rx = tw * 0.5 + 17.5 * k;
    let ry = th * 0.5 + 10.5 * k;
    let sticker_pad_max = (3.2 * 1.14 * k).max(1.6);
    let t_wide = ((tw - 54.0 * k) / (140.0 * k).max(1.0)).clamp(0.0, 1.0);
    let px_pow = 2.0 / (2.10 + 1.65 * t_wide);
    let py_pow = 2.0 / (2.02 + 0.55 * t_wide);

    // Position the comic oval slightly up-left above Mochi's head, strictly clamped inside `screen`
    // both horizontally AND vertically so the top edge NEVER clips on Mini View!
    let pad_x = rx + sticker_pad_max + 8.0 * k;
    let cx = (anchor_x - 18.0 * k).clamp(
        screen.left() + pad_x,
        (screen.right() - pad_x).max(screen.left() + pad_x),
    );
    let float_bob = (now as f32 * 2.4).sin() * 1.1 * k;
    let min_cy = screen.top() + ry * 1.10 + sticker_pad_max + 3.0;
    let cy = (head_top_y - 23.0 * k - ry - exit_rise + float_bob).max(min_cy);
    let center = pos2(cx, cy);

    // Stepped ~7 Hz cartoon boil phase + gentle living tilt (just like Cat Cursor's video).
    let boil_step = (now * 7.0).floor() as f32;
    let boil_phase = boil_step * 1.73;
    let tilt_rad = ((now as f32 * 2.1).sin() * 0.018) - 0.015;

    // 1. Two rising hand-drawn thought circles (`o` then `O`) from Mochi's crown up to the oval.
    let start_dot = pos2(anchor_x - 2.0 * k, head_top_y - 3.5 * k - exit_rise * 0.5);
    let attach_x = (anchor_x - 8.0 * k).clamp(cx - rx * 0.48, cx + rx * 0.48);
    let end_dot = pos2(attach_x, cy + ry * 0.94);
    let dot1_c = start_dot.lerp(end_dot, 0.22) + vec2(1.5 * k, 0.0);
    let dot2_c = start_dot.lerp(end_dot, 0.64) + vec2(-1.5 * k, 0.0);
    paint_hand_drawn_dot(painter, dot1_c, 3.4, 2.9, s_dot1, k, a_dot1, boil_phase + 0.9, 1.1);
    paint_hand_drawn_dot(painter, dot2_c, 5.4, 4.7, s_dot2, k, a_dot2, boil_phase + 2.1, 2.3);

    if a_main <= 0.015 {
        return;
    }

    // 2. Main hand-drawn comic oval with crisp white sticker border & soft drop shadow.
    let srx = rx * s_main;
    let sry = ry * s_main;
    let sticker_pad = (3.2 * s_main * k).max(1.5);
    let sh_off = vec2(0.0, 2.8 * s_main * k);

    let outer_ring: Vec<Pos2> = sample_hand_drawn_oval(
        center,
        srx + sticker_pad,
        sry + sticker_pad,
        px_pow,
        py_pow,
        tilt_rad,
        boil_phase,
        0.0,
        44,
    )
    .into_iter()
    .map(|(_, p)| p)
    .collect();
    let shadow_ring: Vec<Pos2> = outer_ring.iter().map(|&p| p + sh_off).collect();
    let shadow_col = Color32::from_rgba_unmultiplied(6, 8, 18, (48.0 * a_main) as u8);
    let sticker_white = Color32::from_rgba_unmultiplied(255, 255, 255, (250.0 * a_main) as u8);

    paint_center_fan(painter, center + sh_off, &shadow_ring, shadow_col);
    paint_center_fan(painter, center, &outer_ring, sticker_white);

    // 3. Variable-width bold black hand-inked outline (thick calligraphic marker stroke).
    let ink_ring = sample_hand_drawn_oval(center, srx, sry, px_pow, py_pow, tilt_rad, boil_phase, 0.0, 48);
    let n = ink_ring.len();
    for i in 0..n {
        let j = (i + 1) % n;
        let th = ink_ring[i].0;
        let pressure = 0.5 + 0.5 * (th - 0.55).sin();
        let w = ((2.05 + 1.05 * pressure) * s_main * k).max(0.95);
        painter.line_segment([ink_ring[i].1, ink_ring[j].1], Stroke::new(w, ink));
        painter.circle_filled(ink_ring[i].1, (w * 0.48).max(0.45), ink);
    }

    // 4. Signature Cat Cursor sketchy top-left overlapping marker start/end stroke!
    let (st_t, ct_t) = tilt_rad.sin_cos();
    let mut overlap_pts = Vec::with_capacity(11);
    for idx in 0..=10 {
        let u = idx as f32 / 10.0;
        let th = -2.52 + u * 1.02; // top-left arc
        let ca = th.cos();
        let sa = th.sin();
        let sx = ca.signum() * ca.abs().powf(px_pow);
        let sy = sa.signum() * sa.abs().powf(py_pow);
        let flare = (1.0 - u) * 2.2 * s_main * k;
        let lx = sx * (srx + flare);
        let ly = sy * (sry + flare * 0.85);
        overlap_pts.push(pos2(center.x + lx * ct_t - ly * st_t, center.y + lx * st_t + ly * ct_t));
    }
    for idx in 0..10 {
        let u = idx as f32 / 10.0;
        let w = ((1.9 - 0.85 * u) * s_main * k).max(0.65);
        painter.line_segment([overlap_pts[idx], overlap_pts[idx + 1]], Stroke::new(w, ink));
    }

    // 5. Bold dark comic ink text centered cleanly inside the hand-drawn oval.
    let text_pos = pos2(
        center.x - galley.size().x * 0.5,
        center.y - galley.size().y * 0.5,
    );
    painter.galley(text_pos, galley, ink);
}

/// Sample cat-coat fur color along the curved tail shaft (`u = 0.0` hip root -> `1.0` plush rounded tip).
fn sample_tail_fur_color(skin: FurSkin, u: f32) -> Color32 {
    let u = u.clamp(0.0, 1.0);
    match skin {
        FurSkin::Black | FurSkin::Tuxedo => theme::lerp_color(hex(0x090B17), hex(0x04050C), u),
        FurSkin::OrangeTabby => {
            let stripe = ((u * PI * 6.0).sin().max(0.0)).powf(2.2);
            let base = theme::lerp_color(hex(0xFA9F32), hex(0xE87A18), u);
            let banded = theme::lerp_color(base, hex(0xB5470E), stripe * 0.88);
            if u > 0.84 { theme::lerp_color(banded, hex(0xB5470E), (u - 0.84) / 0.16) } else { banded }
        }
        FurSkin::SilverTabby => {
            let stripe = ((u * PI * 6.0).sin().max(0.0)).powf(2.2);
            let base = theme::lerp_color(hex(0xA4ACB8), hex(0x7B8392), u);
            let banded = theme::lerp_color(base, hex(0x363C4A), stripe * 0.88);
            if u > 0.84 { theme::lerp_color(banded, hex(0x363C4A), (u - 0.84) / 0.16) } else { banded }
        }
        FurSkin::Siamese => theme::lerp_color(hex(0xE9D5B5), hex(0x463024), theme::smootherstep(u)),
        FurSkin::Calico => {
            if u < 0.30 {
                hex(0xFAF6F0)
            } else if u < 0.66 {
                theme::lerp_color(hex(0xFAF6F0), hex(0xEE8422), ((u - 0.30) / 0.12).min(1.0))
            } else {
                theme::lerp_color(hex(0xEE8422), hex(0x3E2A22), ((u - 0.66) / 0.14).min(1.0))
            }
        }
        FurSkin::GreyWhite => theme::lerp_color(hex(0x9BA3B0), hex(0x777F8E), u),
    }
}

/// Fill the sitting Cat Cursor chubby tapered-capsule tail using a non-self-intersecting triangle strip
/// along the curved shaft plus a 10-triangle semicircular tip fan.
fn paint_tail_capsule_mesh(painter: &egui::Painter, geom: &TailGeometry, to_body: &impl Fn(f32, f32) -> Pos2, skin: FurSkin) {
    let m = geom.samples.len();
    if m < 2 {
        return;
    }
    let mut mesh = egui::Mesh::default();
    let c_tip = sample_tail_fur_color(skin, 1.0);
    for (k, s) in geom.samples.iter().enumerate() {
        let u = k as f32 / (m - 1) as f32;
        let col = sample_tail_fur_color(skin, u);
        let l = to_body(s.c[0] + s.n[0] * s.r, s.c[1] + s.n[1] * s.r);
        let r = to_body(s.c[0] - s.n[0] * s.r, s.c[1] - s.n[1] * s.r);
        mesh.vertices.push(egui::epaint::Vertex { pos: l, uv: Pos2::ZERO, color: col });
        mesh.vertices.push(egui::epaint::Vertex { pos: r, uv: Pos2::ZERO, color: col });
    }
    for k in 0..(m - 1) as u32 {
        let l0 = k * 2;
        let r0 = l0 + 1;
        let l1 = l0 + 2;
        let r1 = l0 + 3;
        mesh.indices.extend_from_slice(&[l0, r0, r1, l0, r1, l1]);
    }

    // Semicircular rounded tip cap fan around `samples[m - 1].c`.
    let last = geom.samples[m - 1];
    let n_tip = [-geom.tip_dir[1], geom.tip_dir[0]];
    let center_idx = mesh.vertices.len() as u32;
    mesh.vertices.push(egui::epaint::Vertex { pos: to_body(last.c[0], last.c[1]), uv: Pos2::ZERO, color: c_tip });
    const CAP_STEPS: usize = 10;
    for j in 0..=CAP_STEPS {
        let ang = std::f32::consts::FRAC_PI_2 - PI * (j as f32 / CAP_STEPS as f32);
        let (sa, ca) = ang.sin_cos();
        let p = to_body(
            last.c[0] + (geom.tip_dir[0] * ca + n_tip[0] * sa) * last.r,
            last.c[1] + (geom.tip_dir[1] * ca + n_tip[1] * sa) * last.r,
        );
        mesh.vertices.push(egui::epaint::Vertex { pos: p, uv: Pos2::ZERO, color: c_tip });
    }
    for j in 0..CAP_STEPS as u32 {
        mesh.indices.extend_from_slice(&[center_idx, center_idx + 1 + j, center_idx + 2 + j]);
    }
    painter.add(egui::Shape::mesh(mesh));
}

fn paint_gradient_open_stroke_oriented(
    painter: &egui::Painter,
    svg_pts: &[[f32; 2]],
    scr_pts: &[Pos2],
    rim: &[Color32; 5],
    flip_sign: f32,
    width: f32,
    alpha: f32,
) {
    let n = scr_pts.len();
    for i in 0..n.saturating_sub(1) {
        let j = i + 1;
        let mx = 210.0 + ((svg_pts[i][0] + svg_pts[j][0]) * 0.5 - 210.0) * flip_sign;
        let my = (svg_pts[i][1] + svg_pts[j][1]) * 0.5;
        let col = theme::with_alpha(sample_rim_grad(rim, mx, my), alpha);
        painter.line_segment([scr_pts[i], scr_pts[j]], Stroke::new(width, col));
    }
}

fn paint_gradient_closed_stroke_oriented(
    painter: &egui::Painter,
    svg_pts: &[[f32; 2]],
    scr_pts: &[Pos2],
    rim: &[Color32; 5],
    flip_sign: f32,
    width: f32,
    alpha: f32,
) {
    let n = scr_pts.len();
    for i in 0..n {
        let j = (i + 1) % n;
        let mx = 210.0 + ((svg_pts[i][0] + svg_pts[j][0]) * 0.5 - 210.0) * flip_sign;
        let my = (svg_pts[i][1] + svg_pts[j][1]) * 0.5;
        let col = theme::with_alpha(sample_rim_grad(rim, mx, my), alpha);
        painter.line_segment([scr_pts[i], scr_pts[j]], Stroke::new(width, col));
    }
}

fn paint_ellipse_filled(painter: &egui::Painter, center: Pos2, rx: f32, ry: f32, color: Color32) {
    const N: usize = 20;
    let pts: Vec<Pos2> = (0..N)
        .map(|i| {
            let a = i as f32 / N as f32 * TAU;
            pos2(center.x + rx * a.cos(), center.y + ry * a.sin())
        })
        .collect();
    painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
}

fn paint_ellipse_stroke(painter: &egui::Painter, center: Pos2, rx: f32, ry: f32, stroke: Stroke) {
    const N: usize = 28;
    let pts: Vec<Pos2> = (0..N)
        .map(|i| {
            let a = i as f32 / N as f32 * TAU;
            pos2(center.x + rx * a.cos(), center.y + ry * a.sin())
        })
        .collect();
    painter.add(egui::Shape::closed_line(pts, stroke));
}

thread_local! {
    static ACTIVE_FUR: Cell<FurSkin> = const { Cell::new(FurSkin::Black) };
}

fn paint_paw(painter: &egui::Painter, center: Pos2, sc: f32, scale_y: f32, rim: Color32, pad_col: Color32, alpha: f32) {
    let fur = ACTIVE_FUR.with(Cell::get);
    let (pfill, prim, ppad) = fur.paw_colors(rim, pad_col);
    paint_paw_colored(painter, center, sc, scale_y, pfill, prim, ppad, alpha);
}

#[allow(clippy::too_many_arguments)]
fn paint_paw_colored(painter: &egui::Painter, center: Pos2, sc: f32, scale_y: f32, fur_col: Color32, rim: Color32, pad_col: Color32, alpha: f32) {
    let rx = 13.0 * sc;
    let ry = 9.5 * sc * scale_y;
    paint_ellipse_filled(painter, center, rx, ry, theme::with_alpha(fur_col, alpha));
    paint_ellipse_stroke(painter, center, rx, ry, Stroke::new((2.5 * sc).max(1.0), theme::with_alpha(rim, alpha)));
    for (dx, dy) in [(-5.0, -1.0), (0.0, -3.0), (5.0, -1.0)] {
        painter.circle_filled(center + vec2(dx * sc, dy * sc), (1.6 * sc).max(0.75), theme::with_alpha(pad_col, 0.88 * alpha));
    }
}

/// Spinning neon mirror disco ball & sweeping volumetric spotlight cones (matching the reference video).
fn paint_disco_ball_and_beams(
    painter: &egui::Painter,
    to_screen_raw: &impl Fn(f32, f32) -> Pos2,
    sc: f32,
    phase: f32,
    t: f32,
    alpha: f32,
) {
    let a = alpha.clamp(0.0, 1.0);
    let drop_y = (1.0 - a) * -14.0;
    let orb_c = to_screen_raw(210.0, 56.0 + drop_y);
    let r = (29.0 * sc).max(6.5) * (0.85 + 0.15 * a);

    // 1. Two soft sweeping volumetric spotlight cones behind Mochi's head & ears.
    let sway = (t * 2.2).sin() * 34.0;
    let left_beam = vec![
        to_screen_raw(198.0, 74.0 + drop_y),
        to_screen_raw(220.0, 74.0 + drop_y),
        to_screen_raw(215.0 + sway * 0.7, 256.0),
        to_screen_raw(110.0 + sway, 256.0),
    ];
    let right_beam = vec![
        to_screen_raw(202.0, 74.0 + drop_y),
        to_screen_raw(224.0, 74.0 + drop_y),
        to_screen_raw(310.0 - sway, 256.0),
        to_screen_raw(205.0 - sway * 0.7, 256.0),
    ];
    painter.add(egui::Shape::convex_polygon(left_beam, theme::with_alpha(hex(0x3B66FF), 0.16 * a), Stroke::NONE));
    painter.add(egui::Shape::convex_polygon(right_beam, theme::with_alpha(hex(0xF396D8), 0.15 * a), Stroke::NONE));

    // Subtle suspension cord above the orb
    painter.line_segment(
        [to_screen_raw(210.0, 14.0 + drop_y), pos2(orb_c.x, orb_c.y - r)],
        Stroke::new(0.85, theme::with_alpha(hex(0x94B8FF), 0.42 * a)),
    );

    // 2. Soft halo glow around disco orb
    painter.circle_filled(orb_c, r * 1.48, theme::with_alpha(hex(0x7B8CFF), 0.16 * a));
    painter.circle_filled(orb_c, r * 1.18, theme::with_alpha(hex(0xF396D8), 0.14 * a));

    // 3. Spherical Cobalt-Indigo-Lavender core
    painter.circle_filled(orb_c, r, theme::with_alpha(hex(0x1E2F7A), a));
    painter.circle_filled(orb_c + vec2(-r * 0.24, -r * 0.24), r * 0.62, theme::with_alpha(hex(0x5E8BFF), 0.55 * a));
    painter.circle_filled(orb_c + vec2(r * 0.25, r * 0.26), r * 0.48, theme::with_alpha(hex(0xF396D8), 0.34 * a));

    // 4. Subtle latitude & rotating longitude grid lines
    let grid_st = Stroke::new(0.65, theme::with_alpha(hex(0xC49BFF), 0.38 * a));
    for dy_frac in [-0.45f32, 0.0, 0.45] {
        let half_w = (1.0 - dy_frac * dy_frac).max(0.0).sqrt() * r;
        let y = orb_c.y + dy_frac * r;
        painter.line_segment([pos2(orb_c.x - half_w, y), pos2(orb_c.x + half_w, y)], grid_st);
    }
    for k in 0..3 {
        let lon = ((phase + k as f32 / 3.0).fract() - 0.5) * PI;
        let rx = lon.sin().abs() * r;
        paint_ellipse_stroke(painter, orb_c, rx.max(0.6), r, grid_st);
    }

    // 5. Scrolling glinting mirror-ball square facets
    const TILES: [(f32, f32, u32); 7] = [
        (0.08, -0.44, 0xFFFFFF),
        (0.24, -0.10, 0x94B8FF),
        (0.41, 0.26, 0xF396D8),
        (0.56, -0.32, 0xC49BFF),
        (0.71, 0.04, 0xFFFFFF),
        (0.84, 0.38, 0x94B8FF),
        (0.95, -0.18, 0xFFB7E4),
    ];
    let tile_sz = (r * 0.28).max(1.8);
    for (u0, v_norm, rgb) in TILES {
        let u = (u0 + phase).fract();
        let ang = (u - 0.5) * PI; // -PI/2..PI/2 visible front hemisphere
        let horiz_r = (1.0 - v_norm * v_norm).max(0.0).sqrt();
        let sx = orb_c.x + ang.sin() * horiz_r * r * 0.84;
        let sy = orb_c.y + v_norm * r * 0.84;
        let vis = ang.cos().clamp(0.0, 1.0);
        if vis > 0.25 {
            let tw = 0.55 + 0.45 * ((t * 5.2 + u0 * 14.0).sin() * 0.5 + 0.5);
            let rect = Rect::from_center_size(pos2(sx, sy), vec2(tile_sz * vis, tile_sz));
            painter.rect_filled(rect, 0.5, theme::with_alpha(hex(rgb), (vis * tw * a).clamp(0.0, 1.0)));
        }
    }

    // 6. Crisp bright neon outer rim + top-left specular glint
    painter.circle_stroke(orb_c, r, Stroke::new(1.15, theme::with_alpha(hex(0xF4ECFF), 0.90 * a)));
    painter.circle_filled(orb_c + vec2(-r * 0.34, -r * 0.36), (r * 0.16).max(1.1), theme::with_alpha(Color32::WHITE, 0.92 * a));
}

/// Handheld glowing neon karaoke microphone with diagonal criss-cross mesh grille,
/// pulsing acoustic wave rings, and Mochi's right paw clasping the handle.
fn paint_karaoke_mic(
    painter: &egui::Painter,
    to_body: &impl Fn(f32, f32) -> Pos2,
    sc: f32,
    phase: f32,
    t: f32,
    alpha: f32,
) {
    let a = alpha.clamp(0.0, 1.0);
    // Gentle vocal rhythm bob + subtle wrist tilt
    let bob_y = (t * 4.4).sin() * 3.0;
    let bob_x = (t * 2.2).cos() * 2.0;

    // Mic head sits just below-right of Mochi's mouth; handle angles down-right (~44 deg).
    let head_svg = [223.0 + bob_x, 183.0 + bob_y];
    let end_svg = [265.0 + bob_x * 0.7, 226.0 + bob_y * 0.6];
    let head = to_body(head_svg[0], head_svg[1]);
    let tail_end = to_body(end_svg[0], end_svg[1]);

    let axis = tail_end - head;
    let len = axis.length().max(1.0);
    let dir = axis / len;
    let perp = vec2(-dir.y, dir.x);
    let head_r = (16.5 * sc).max(3.6);

    // 1. Expanding translucent sound-wave rings around the mic head
    for offset in [0.0f32, 0.5] {
        let f = (phase + offset).fract();
        let ring_r = head_r * (1.12 + 1.08 * f);
        let ring_a = (1.0 - f).powf(1.4) * 0.42 * a;
        let col = if offset < 0.25 { hex(0x94B8FF) } else { hex(0xFFA6D6) };
        painter.circle_stroke(head, ring_r, Stroke::new((1.35 * sc).max(0.7), theme::with_alpha(col, ring_a)));
    }

    // 2. Angled cylindrical mic handle (dark core + cobalt-pink neon glow & crisp rim)
    let h_start = head + dir * (head_r * 0.78);
    let h_end = tail_end;
    let w_top = (6.8 * sc).max(1.7);
    let w_bot = (5.0 * sc).max(1.3);
    let handle_poly = vec![
        h_start + perp * w_top,
        h_end + perp * w_bot,
        h_end - perp * w_bot,
        h_start - perp * w_top,
    ];
    // Outer soft blue-pink halo along the handle
    painter.line_segment([h_start, h_end], Stroke::new(w_top * 2.9, theme::with_alpha(hex(0x5E8BFF), 0.24 * a)));
    painter.add(egui::Shape::convex_polygon(handle_poly.clone(), theme::with_alpha(hex(0x07091C), a), Stroke::NONE));
    painter.add(egui::Shape::closed_line(handle_poly, Stroke::new((2.2 * sc).max(0.9), theme::with_alpha(hex(0x7B8CFF), 0.92 * a))));
    // Glowing end-cap & collar accent
    painter.line_segment(
        [h_end - perp * (w_bot * 1.15), h_end + perp * (w_bot * 1.15)],
        Stroke::new((3.0 * sc).max(1.1), theme::with_alpha(hex(0xFFA6D6), 0.95 * a)),
    );
    painter.line_segment(
        [h_start - perp * (w_top * 1.05), h_start + perp * (w_top * 1.05)],
        Stroke::new((2.4 * sc).max(0.95), theme::with_alpha(Color32::WHITE, 0.85 * a)),
    );

    // 3. Round neon mesh mic grille head
    painter.circle_filled(head, head_r * 1.38, theme::with_alpha(hex(0xFFA6D6), 0.22 * a));
    painter.circle_filled(head, head_r, theme::with_alpha(hex(0x3B66FF), 0.94 * a));
    // Soft upper-left pink-magenta sheen + specular spot inside the mesh ball
    painter.circle_filled(head + vec2(-head_r * 0.28, -head_r * 0.24), head_r * 0.64, theme::with_alpha(hex(0xF396D8), 0.68 * a));
    painter.circle_filled(head + vec2(-head_r * 0.36, -head_r * 0.34), head_r * 0.34, theme::with_alpha(Color32::WHITE, 0.62 * a));

    // Crisp diagonal criss-cross wire mesh clipped mathematically to the circle chord
    let mesh_st = Stroke::new((1.15 * sc).max(0.6), theme::with_alpha(Color32::WHITE, 0.72 * a));
    let mesh_r = head_r * 0.92;
    for frac in [-0.52f32, 0.0, 0.52] {
        let d = frac * mesh_r;
        let half = (mesh_r * mesh_r - d * d).max(0.0).sqrt();
        // Lines parallel to handle axis
        let c1 = head + perp * d;
        painter.line_segment([c1 - dir * half, c1 + dir * half], mesh_st);
        // Lines perpendicular to handle axis
        let c2 = head + dir * d;
        painter.line_segment([c2 - perp * half, c2 + perp * half], mesh_st);
    }

    // Bright luminous white outer ring on the mic grille
    painter.circle_stroke(head, head_r, Stroke::new((2.5 * sc).max(1.05), theme::with_alpha(Color32::WHITE, 0.96 * a)));

    // 4. Right paw gripping the mic handle (~68% down the handle)
    let grip = h_start + (h_end - h_start) * 0.62;
    let paw_rx = (16.0 * sc).max(3.6);
    let paw_ry = (12.0 * sc).max(2.7);
    // Oriented ellipse aligned cleanly across the handle
    let mut paw_pts = Vec::with_capacity(20);
    for i in 0..20 {
        let ang = (i as f32 / 20.0) * TAU;
        let (sa, ca) = ang.sin_cos();
        // Rotate slightly perpendicular to handle so the paw wraps naturally around it
        paw_pts.push(grip + perp * (ca * paw_rx) + dir * (sa * paw_ry));
    }
    let (mic_paw_fill, mic_paw_rim, _) = ACTIVE_FUR.with(Cell::get).paw_colors(hex(0xFFA6D6), hex(0xFFB7E4));
    painter.add(egui::Shape::closed_line(paw_pts.clone(), Stroke::new((5.6 * sc).max(2.0), theme::with_alpha(hex(0xFFA6D6), 0.32 * a))));
    painter.add(egui::Shape::convex_polygon(paw_pts.clone(), theme::with_alpha(mic_paw_fill, a), Stroke::NONE));
    painter.add(egui::Shape::closed_line(paw_pts, Stroke::new((2.6 * sc).max(1.05), theme::with_alpha(mic_paw_rim, 0.96 * a))));
    // Tiny curved inner paw highlight matching reference video
    let mut inner_arc = Vec::with_capacity(7);
    for i in 0..=6 {
        let ang = -0.85 + (i as f32 / 6.0) * 1.45;
        let (sa, ca) = ang.sin_cos();
        inner_arc.push(grip + perp * (ca * paw_rx * 0.52) - dir * (sa * paw_ry * 0.45 + paw_ry * 0.12));
    }
    painter.add(egui::Shape::line(inner_arc, Stroke::new((1.5 * sc).max(0.75), theme::with_alpha(hex(0xFFB7E4), 0.85 * a))));
}

/// Render a single large Cat-Cursor-proportioned Mochi eye (`~2.4x` larger than v1.5.3) with
/// physical upper-eyelid-dominant blinking (fast snap-close, curved closed-lid arc, velvet upper
/// lid curtain, horizontal volume preservation, and elastic wide-open spring rebound).
#[allow(clippy::too_many_arguments)]
fn paint_cat_cursor_eye(
    painter: &egui::Painter,
    center: Pos2,
    sc: f32,
    base_rx: f32,
    base_ry: f32,
    foreshorten: f32,
    blink_amt: f32,
    gaze_screen: Vec2,
    pupil_scale: f32,
    iris_col: Color32,
    glow_col: Color32,
    glint_col: Color32,
    dewy: bool,
    _fur_lid_col: Color32,
    dark_face: bool,
) {
    let c = blink_amt.clamp(0.0, 1.0);
    let rebound = (-blink_amt).clamp(0.0, 0.08);
    let rx = (base_rx * foreshorten * (1.0 + 0.085 * c - 0.03 * rebound)) * sc;
    let ry_open = (base_ry * (1.0 + 0.06 * rebound)) * sc;
    let ry = (ry_open * (1.0 - 0.90 * c)).max(1.25 * sc);
    // Upper eyelid sweeps 76% downward while lower cheek lifts 24%, shifting the aperture down naturally.
    let lid_shift_y = base_ry * 0.34 * c * sc;
    let eye_c = center + vec2(0.0, lid_shift_y);

    let is_dark_iris = (iris_col.r() as u16 + iris_col.g() as u16 + iris_col.b() as u16) < 96;
    if c > 0.80 {
        // Curved feline closed-eyelid arc (`︶`) at peak blink with adaptive contrast for light/dark fur.
        let half_w = rx * 0.92;
        let dip = 2.6 * sc * (1.0 + 0.25 * (c - 0.80) / 0.20);
        let p0 = [eye_c.x - half_w, eye_c.y - dip * 0.35];
        let pc = [eye_c.x, eye_c.y + dip];
        let p1 = [eye_c.x + half_w, eye_c.y - dip * 0.35];
        let mut pts = vec![p0];
        quad(p0, pc, p1, 8, &mut pts);
        let scr: Vec<Pos2> = pts.iter().map(|&[x, y]| pos2(x, y)).collect();
        let lid_col = if !dark_face {
            hex(0x261D1A)
        } else if is_dark_iris {
            hex(0xE8EEFF)
        } else {
            iris_col
        };
        if dark_face {
            painter.add(egui::Shape::line(scr.clone(), Stroke::new((5.2 * sc).max(2.0), theme::with_alpha(glow_col, 0.28))));
        }
        painter.add(egui::Shape::line(scr, Stroke::new((3.4 * sc).max(1.3), lid_col)));
        return;
    }

    // 1. Subtle luminous neon halo around the big iris so it melts softly into Mochi's velvet face.
    if dark_face {
        paint_ellipse_filled(painter, eye_c, rx * 1.14, ry * 1.14, theme::with_alpha(glow_col, 0.22 * (1.0 - 0.35 * c)));
    }
    // 2. Crisp bright Cat-Cursor-scale iris oval (dark outline on light fur, white rim for Black eye on dark fur!).
    paint_ellipse_filled(painter, eye_c, rx, ry, iris_col);
    if is_dark_iris && dark_face {
        paint_ellipse_stroke(painter, eye_c, rx, ry, Stroke::new((2.8 * sc).max(1.2), Color32::WHITE));
    } else if !dark_face {
        paint_ellipse_stroke(painter, eye_c, rx, ry, Stroke::new((2.0 * sc).max(0.95), theme::with_alpha(hex(0x261D1A), 0.86)));
    }

    // 3. Large velvet-dark gaze-tracking pupil sliding inside the luminous iris ring!
    let p_rx = (rx * 0.65 * pupil_scale).min(rx * 0.88);
    let p_ry = (ry * 0.68 * pupil_scale).min(ry * 0.88);
    let max_gx = (rx - p_rx - 0.85 * sc).max(0.25);
    let max_gy = (ry - p_ry - 0.85 * sc).max(0.20);
    let glen = gaze_screen.length().max(1.0);
    let g_clamped = gaze_screen / glen;
    let pupil_c = eye_c + vec2(g_clamped.x * max_gx, g_clamped.y * max_gy);
    paint_ellipse_filled(painter, pupil_c, p_rx, p_ry, hex(0x050611));

    // 4. Lively specular catchlight glints (naturally covered as the upper eyelid descends).
    let open_a = (1.0 - c * 1.55).clamp(0.0, 1.0);
    if open_a > 0.08 {
        let glint_r = (2.65 * sc).max(0.95);
        painter.circle_filled(
            pupil_c + vec2(-p_rx * 0.34, -p_ry * 0.34),
            glint_r,
            theme::with_alpha(glint_col, 0.96 * open_a),
        );
        if dewy || pupil_scale >= 0.85 {
            painter.circle_filled(
                pupil_c + vec2(p_rx * 0.30, p_ry * 0.32),
                (1.25 * sc).max(0.55),
                theme::with_alpha(Color32::WHITE, (if dewy { 0.88 } else { 0.62 }) * open_a),
            );
        }
    }

    // 5. Sleek curved upper-eyelid lash arc tracing the top edge of the squashing eye mid-blink
    // (no opaque forehead rectangle so gradient/patterned skins like Siamese, Calico & Tabby stay 100% clean!).
    if c > 0.08 {
        let mut lash_pts = Vec::with_capacity(9);
        for i in 0..=8 {
            let u = i as f32 / 8.0;
            let ang = PI + u * PI;
            let (sa, ca) = ang.sin_cos();
            lash_pts.push(pos2(eye_c.x + ca * rx * 0.98, eye_c.y + sa * ry));
        }
        let lash_col = if !dark_face {
            hex(0x261D1A)
        } else if is_dark_iris {
            hex(0xE8EEFF)
        } else {
            iris_col
        };
        painter.add(egui::Shape::line(
            lash_pts,
            Stroke::new(((2.0 + 1.3 * c) * sc).max(0.95), theme::with_alpha(lash_col, (0.35 + 0.60 * c).min(0.95))),
        ));
    }
}

/// Paint a grumpy eye cleanly clipped below an angled brow chord (zero opaque forehead overpaint!).
#[allow(clippy::too_many_arguments)]
fn paint_grumpy_eye(
    painter: &egui::Painter,
    center: Pos2,
    sc: f32,
    slope_sign: f32, // +1.0 left eye (slopes down-right), -1.0 right eye (slopes down-left)
    gaze_screen: Vec2,
    iris_col: Color32,
    glow_col: Color32,
    dark_face: bool,
) {
    let rx = STD_EYE_RX * sc;
    let ry = STD_EYE_RY * sc;
    let brow_y = |px: f32| center.y - ry * 0.36 + (px - center.x) * slope_sign * 0.22;

    let build_clipped = |c: Pos2, erx: f32, ery: f32| -> Vec<Pos2> {
        let mut pts = Vec::with_capacity(22);
        for i in 0..20 {
            let ang = (i as f32 / 20.0) * TAU;
            let px = c.x + erx * ang.cos();
            let py = (c.y + ery * ang.sin()).max(brow_y(px));
            pts.push(pos2(px, py));
        }
        pts
    };

    let is_dark_iris = (iris_col.r() as u16 + iris_col.g() as u16 + iris_col.b() as u16) < 96;
    if dark_face {
        let halo_pts = build_clipped(center, rx * 1.12, ry * 1.12);
        painter.add(egui::Shape::convex_polygon(halo_pts, theme::with_alpha(glow_col, 0.20), Stroke::NONE));
    }
    let iris_pts = build_clipped(center, rx, ry);
    painter.add(egui::Shape::convex_polygon(iris_pts.clone(), iris_col, Stroke::NONE));
    if is_dark_iris && dark_face {
        painter.add(egui::Shape::closed_line(iris_pts, Stroke::new((2.6 * sc).max(1.1), Color32::WHITE)));
    } else if !dark_face {
        painter.add(egui::Shape::closed_line(iris_pts, Stroke::new((1.9 * sc).max(0.9), theme::with_alpha(hex(0x261D1A), 0.86))));
    }

    let p_rx = rx * 0.65;
    let p_ry = ry * 0.68;
    let max_gx = (rx - p_rx - 0.85 * sc).max(0.25);
    let max_gy = (ry - p_ry - 0.85 * sc).max(0.20);
    let glen = gaze_screen.length().max(1.0);
    let g_clamped = gaze_screen / glen;
    let pupil_c = center + vec2(g_clamped.x * max_gx, g_clamped.y * max_gy + 1.2 * sc);
    let pupil_pts = build_clipped(pupil_c, p_rx, p_ry);
    painter.add(egui::Shape::convex_polygon(pupil_pts, hex(0x050611), Stroke::NONE));

    let glint_pos = pupil_c + vec2(-p_rx * 0.30, -p_ry * 0.14);
    if glint_pos.y > brow_y(glint_pos.x) + 1.2 * sc {
        painter.circle_filled(glint_pos, (2.4 * sc).max(0.9), Color32::WHITE);
    }

    let x0 = center.x - rx * 1.08;
    let x1 = center.x + rx * 1.08;
    let brow_col = if dark_face { hex(0xF4ECFF) } else { hex(0x261D1A) };
    painter.line_segment(
        [pos2(x0, brow_y(x0)), pos2(x1, brow_y(x1))],
        Stroke::new((3.8 * sc).max(1.45), brow_col),
    );
}

/// Radiate spiky soot-sprite fur tufts outward around Mochi's contour during `CuteAction::PuffUp` (Image 4).
fn apply_puff_spikes(body_svg: &mut [[f32; 2]], puff_amt: f32, t: f32) {
    for (i, pt) in body_svg.iter_mut().enumerate() {
        // Keep floor edge grounded and avoid distorting sharp ear tips too harshly
        let y = pt[1];
        if y > 252.0 {
            continue;
        }
        let dx = pt[0] - 210.0;
        let dy = pt[1] - 194.0;
        let len = dx.hypot(dy).max(1.0);
        let floor_fade = theme::smootherstep(((254.0 - y) / 26.0).clamp(0.0, 1.0));
        let spike = if i % 2 == 0 { 1.0 } else { -0.22 };
        let jitter = 0.85 + 0.15 * (t * 20.0 + i as f32 * 1.7).sin();
        let disp = puff_amt * floor_fade * (14.5 * spike + 3.5) * jitter;
        pt[0] += (dx / len) * disp;
        pt[1] += (dy / len) * disp;
    }
}

/// Image 2: Two glowing neon pink-magenta concert lightsticks waved vigorously left & right.
fn paint_lightsticks(painter: &egui::Painter, to_body: &impl Fn(f32, f32) -> Pos2, sc: f32, elapsed: f32) {
    let wave = (elapsed / 0.42 * TAU).sin();
    let sticks = [
        ([112.0, 214.0], -18.0 + 26.0 * wave, hex(0xFF78C4)),
        ([308.0, 206.0], 18.0 + 26.0 * wave, hex(0xFF8AD4)),
    ];
    for ([bx, by], deg, glow_col) in sticks {
        let rad = (deg - 90.0).to_radians();
        let (sa, ca) = rad.sin_cos();
        let base = to_body(bx, by);
        let grip_top = to_body(bx + ca * 22.0, by + sa * 22.0);
        let tip = to_body(bx + ca * 96.0, by + sa * 96.0);
        // Outer neon pink bloom + vibrant tube + bright white hot core
        painter.line_segment([grip_top, tip], Stroke::new((26.0 * sc).max(6.0), theme::with_alpha(glow_col, 0.28)));
        painter.line_segment([grip_top, tip], Stroke::new((16.5 * sc).max(4.0), theme::with_alpha(glow_col, 0.88)));
        painter.circle_filled(tip, (8.2 * sc).max(2.0), theme::with_alpha(glow_col, 0.92));
        painter.circle_filled(grip_top, (8.2 * sc).max(2.0), theme::with_alpha(glow_col, 0.92));
        painter.line_segment([grip_top, tip], Stroke::new((7.2 * sc).max(2.0), theme::with_alpha(hex(0xFFF2FA), 0.94)));
        painter.circle_filled(tip, (3.6 * sc).max(1.0), Color32::WHITE);
        // Dark handle grip + cute tiny paw clasping the handle
        painter.line_segment([base, grip_top], Stroke::new((10.5 * sc).max(2.8), hex(0x161826)));
        paint_paw(painter, base.lerp(grip_top, 0.45), sc * 0.85, 0.95, glow_col, hex(0xFFF0F8), 1.0);
    }
}

/// Image 3: Naughty Mochi rhythmically nudging a white ceramic mug 3 times before shoving it into true-gravity free-fall!
fn paint_push_cup(painter: &egui::Painter, to_screen_raw: &impl Fn(f32, f32) -> Pos2, sc: f32, p: f32) {
    const DUR: f32 = 3.55;
    let fall_t = if p > 0.63 { (p - 0.63) * DUR } else { 0.0 };
    let alpha = if p < 0.10 {
        theme::smootherstep(p / 0.10)
    } else if fall_t > 0.38 {
        1.0 - theme::smootherstep(((fall_t - 0.38) / 0.16).clamp(0.0, 1.0))
    } else {
        1.0
    };
    if alpha <= 0.02 {
        return;
    }

    // Continuous 3-nudge rigid-body kinematics + real ballistic gravity drop (`g = 2600 SVG u/s^2`).
    let (cx, cy, rot_deg, tap_flash) = if p < 0.16 {
        // Seated flat on toolbar floor (`cy + 22 = 260`).
        (318.0, 238.0, 0.0, 0.0)
    } else if p < 0.36 {
        // Nudge #1: slides 16u with kinetic friction deceleration + damped wobble, settles flat.
        let t1 = ((p - 0.16) / 0.18).clamp(0.0, 1.0);
        let slide = 1.0 - (1.0 - (t1 / 0.50).min(1.0)).powi(3);
        let rot = 11.5 * (t1 * PI * 2.2).sin() * (-t1 * 4.2).exp() * (1.0 - t1);
        let flash = (1.0 - (t1 / 0.35).min(1.0)).max(0.0);
        (318.0 + 16.0 * slide, 238.0 - 0.18 * rot.abs(), rot, flash)
    } else if p < 0.565 {
        // Nudge #2: slides 20u onto the ledge edge, rocks hard and teeters dangerously at +7.5 deg!
        let t2 = ((p - 0.36) / 0.18).clamp(0.0, 1.0);
        let slide = 1.0 - (1.0 - (t2 / 0.50).min(1.0)).powi(3);
        let base_tilt = 7.5 * theme::smootherstep((t2 / 0.45).min(1.0));
        let wobble = 13.5 * (t2 * PI * 2.5).sin() * (-t2 * 3.4).exp() * (1.0 - t2);
        // Subtle nervous micro-tremor while poised on the brink before nudge #3.
        let teeter = if p > 0.52 {
            let u = (p - 0.52) / 0.045;
            1.2 * (u * PI * 3.0).sin()
        } else {
            0.0
        };
        let rot = base_tilt + wobble + teeter;
        let flash = (1.0 - (t2 / 0.35).min(1.0)).max(0.0);
        (334.0 + 20.0 * slide, 238.0 - 0.18 * rot.abs(), rot, flash)
    } else if p < 0.63 {
        // Nudge #3 (Final shove): crosses center of mass over the lip & accelerates tipping!
        let u = ((p - 0.565) / 0.065).clamp(0.0, 1.0);
        let rot = 7.5 + 44.5 * u * u;
        let flash = (1.0 - (u / 0.55).min(1.0)).max(0.0);
        (354.0 + 18.0 * u, 236.65 + 13.35 * u * u, rot, flash)
    } else {
        // Free-fall projectile under true gravity (`g = 2600`, `vy0 = 120`, `vx0 = 105`, spin `385 deg/s + torque`).
        let t = fall_t;
        let cx = 372.0 + 105.0 * t * (1.0 - 0.18 * t.min(1.0));
        let cy = 250.0 + 120.0 * t + 0.5 * 2600.0 * t * t;
        let rot = 52.0 + 385.0 * t + 180.0 * t * t;
        (cx, cy, rot, 0.0)
    };

    let c = to_screen_raw(cx, cy);
    let (sr, cr) = rot_deg.to_radians().sin_cos();
    let xform = |lx: f32, ly: f32| pos2(c.x + (lx * cr - ly * sr) * sc, c.y + (lx * sr + ly * cr) * sc);

    let white = Color32::from_rgba_unmultiplied(248, 250, 255, (245.0 * alpha) as u8);
    let ink = Color32::from_rgba_unmultiplied(16, 18, 28, (245.0 * alpha) as u8);
    let coffee = Color32::from_rgba_unmultiplied(46, 30, 22, (238.0 * alpha) as u8);

    // Subtle crisp comic tap lines on left side of mug during each rhythmic nudge.
    if tap_flash > 0.05 {
        let ta = tap_flash * alpha * 0.85;
        let tap_col = theme::with_alpha(Color32::WHITE, ta);
        for (oy, dx) in [(-10.0f32, 0.0f32), (2.0, -3.0)] {
            let p0 = to_screen_raw(cx - 26.0 + dx, cy + oy - 4.0);
            let p1 = to_screen_raw(cx - 21.0 + dx, cy + oy);
            let p2 = to_screen_raw(cx - 26.0 + dx, cy + oy + 4.0);
            painter.line_segment([p0, p1], Stroke::new((1.5 * sc).max(0.8), tap_col));
            painter.line_segment([p1, p2], Stroke::new((1.5 * sc).max(0.8), tap_col));
        }
    }

    // Mug handle on right side
    let mut handle = Vec::with_capacity(9);
    for i in 0..=8 {
        let ang = -std::f32::consts::FRAC_PI_2 + PI * (i as f32 / 8.0);
        handle.push(xform(18.0 + ang.cos() * 11.0, 2.0 + ang.sin() * 11.0));
    }
    painter.add(egui::Shape::line(handle.clone(), Stroke::new((5.2 * sc).max(1.8), white)));
    painter.add(egui::Shape::line(handle, Stroke::new((2.6 * sc).max(1.0), ink)));

    // Mug body polygon (rounded tapered cup)
    let cup_pts = vec![
        xform(-19.0, -20.0),
        xform(19.0, -20.0),
        xform(16.0, 19.0),
        xform(9.0, 22.0),
        xform(-9.0, 22.0),
        xform(-16.0, 19.0),
    ];
    painter.add(egui::Shape::convex_polygon(cup_pts.clone(), white, Stroke::NONE));
    painter.add(egui::Shape::closed_line(cup_pts, Stroke::new((2.6 * sc).max(1.0), ink)));
    // Dark coffee rim inside top (sloshes slightly on nudges)
    let slosh = (rot_deg * 0.08).clamp(-2.5, 2.5);
    painter.line_segment(
        [xform(-15.0, -15.0 - slosh), xform(15.0, -15.0 + slosh)],
        Stroke::new((4.5 * sc).max(1.4), coffee),
    );

    // Ballistic coffee splash droplets separating from the tipping mug + high-speed fall streaks!
    if p >= 0.59 {
        let t_drop = (p - 0.59) * DUR;
        let sa = (1.0 - (t_drop / 0.56).clamp(0.0, 1.0)).powf(0.75);
        if sa > 0.02 {
            // 5 droplets with independent upward/outward splash impulse + real gravity (`g = 2150`).
            let drops: [(f32, f32, f32, f32, f32); 5] = [
                (0.0, -4.0, 145.0, -165.0, 4.3),
                (6.0, 0.0, 195.0, -120.0, 3.6),
                (-4.0, -8.0, 105.0, -215.0, 3.2),
                (10.0, -2.0, 165.0, -75.0, 2.8),
                (-2.0, 2.0, 75.0, -145.0, 2.4),
            ];
            for (ox, oy, vx, vy, rad) in drops {
                let dx = 376.0 + ox + vx * t_drop;
                let dy = 224.0 + oy + vy * t_drop + 0.5 * 2150.0 * t_drop * t_drop;
                let dp = to_screen_raw(dx, dy);
                painter.circle_filled(dp, (rad * sc).max(1.1), theme::with_alpha(coffee, sa));
            }
        }

        // Crisp downward speed-streaks trailing above the plummeting mug as gravity accelerates it.
        if fall_t > 0.06 {
            let speed_k = ((fall_t - 0.06) / 0.25).clamp(0.0, 1.0);
            let streak_len = (16.0 + 36.0 * speed_k) * sc;
            let streak_col = theme::with_alpha(Color32::WHITE, alpha * speed_k * 0.65);
            for (ox, oy) in [(-14.0f32, -26.0f32), (10.0, -30.0), (0.0, -36.0)] {
                let tip = to_screen_raw(cx + ox, cy + oy);
                let tail = pos2(tip.x - 4.0 * sc, tip.y - streak_len);
                painter.line_segment([tail, tip], Stroke::new((1.4 * sc).max(0.8), streak_col));
            }
        }
    }
}

/// Image 7: Cozy warm kraft-brown cardboard box rendered in front of Mochi's lower torso!
fn paint_cardboard_box(painter: &egui::Painter, to_screen_raw: &impl Fn(f32, f32) -> Pos2, sc: f32, p: f32) {
    let a = if p < 0.14 {
        theme::smootherstep(p / 0.14)
    } else if p > 0.84 {
        1.0 - theme::smootherstep((p - 0.84) / 0.16)
    } else {
        1.0
    };
    if a <= 0.02 {
        return;
    }
    let rise = (1.0 - a) * 18.0;
    let front_col = Color32::from_rgba_unmultiplied(190, 122, 60, (248.0 * a) as u8);
    let flap_col = Color32::from_rgba_unmultiplied(238, 178, 114, (248.0 * a) as u8);
    let shade_col = Color32::from_rgba_unmultiplied(142, 86, 38, (230.0 * a) as u8);
    let edge_col = Color32::from_rgba_unmultiplied(92, 54, 22, (220.0 * a) as u8);

    // Side open flaps flaring outward left & right
    let left_flap = vec![
        to_screen_raw(122.0, 198.0 + rise),
        to_screen_raw(140.0, 198.0 + rise),
        to_screen_raw(114.0, 222.0 + rise),
        to_screen_raw(94.0, 214.0 + rise),
    ];
    let right_flap = vec![
        to_screen_raw(280.0, 198.0 + rise),
        to_screen_raw(298.0, 198.0 + rise),
        to_screen_raw(326.0, 214.0 + rise),
        to_screen_raw(306.0, 222.0 + rise),
    ];
    painter.add(egui::Shape::convex_polygon(left_flap.clone(), flap_col, Stroke::NONE));
    painter.add(egui::Shape::convex_polygon(right_flap.clone(), flap_col, Stroke::NONE));
    painter.add(egui::Shape::closed_line(left_flap, Stroke::new(1.0, edge_col)));
    painter.add(egui::Shape::closed_line(right_flap, Stroke::new(1.0, edge_col)));

    // Main front box body
    let box_body = vec![
        to_screen_raw(122.0, 200.0 + rise),
        to_screen_raw(298.0, 200.0 + rise),
        to_screen_raw(292.0, 262.0 + rise),
        to_screen_raw(128.0, 262.0 + rise),
    ];
    painter.add(egui::Shape::convex_polygon(box_body.clone(), front_col, Stroke::NONE));
    // Subtle crease shadow under front flap
    let crease = vec![
        to_screen_raw(124.0, 214.0 + rise),
        to_screen_raw(296.0, 214.0 + rise),
        to_screen_raw(294.0, 224.0 + rise),
        to_screen_raw(126.0, 224.0 + rise),
    ];
    painter.add(egui::Shape::convex_polygon(crease, shade_col, Stroke::NONE));
    painter.add(egui::Shape::closed_line(box_body, Stroke::new((1.6 * sc).max(0.9), edge_col)));

    // Front folded-down cardboard flap lip
    let front_flap = vec![
        to_screen_raw(122.0, 198.0 + rise),
        to_screen_raw(298.0, 198.0 + rise),
        to_screen_raw(308.0, 218.0 + rise),
        to_screen_raw(112.0, 218.0 + rise),
    ];
    painter.add(egui::Shape::convex_polygon(front_flap.clone(), flap_col, Stroke::NONE));
    painter.add(egui::Shape::closed_line(front_flap, Stroke::new((1.5 * sc).max(0.85), edge_col)));
}

/// Image 8: Bright orange yarn ball hugged/batted by Mochi with a playful trailing orange yarn strand!
fn paint_yarn_ball(painter: &egui::Painter, to_body: &impl Fn(f32, f32) -> Pos2, sc: f32, p: f32, t: f32) {
    let a = if p < 0.14 {
        theme::smootherstep(p / 0.14)
    } else if p > 0.84 {
        1.0 - theme::smootherstep((p - 0.84) / 0.16)
    } else {
        1.0
    };
    if a <= 0.02 {
        return;
    }
    let jiggle = (t * 6.5).sin() * 3.5;
    let c = to_body(134.0 + jiggle * 0.5, 214.0 - jiggle.abs() * 0.7);
    let r = (34.0 * sc).max(7.5);
    let orange = Color32::from_rgba_unmultiplied(255, 136, 32, (248.0 * a) as u8);
    let hi = Color32::from_rgba_unmultiplied(255, 184, 96, (220.0 * a) as u8);
    let strand = Color32::from_rgba_unmultiplied(212, 92, 16, (230.0 * a) as u8);

    // Plush orange yarn ball + curved crisscross yarn wrap texture
    painter.circle_filled(c, r, orange);
    painter.circle_filled(c + vec2(-r * 0.25, -r * 0.25), r * 0.55, hi);
    for (ang_off, bend) in [(-0.55f32, 0.35f32), (0.25, -0.30), (1.05, 0.28)] {
        let mut pts = Vec::with_capacity(9);
        for k in 0..=8 {
            let u = k as f32 / 8.0 - 0.5;
            let a_rot = ang_off + t * 0.9;
            let (sr, cr) = a_rot.sin_cos();
            let lx = u * r * 1.85;
            let ly = (0.25 - u * u) * r * 2.2 * bend;
            pts.push(pos2(c.x + lx * cr - ly * sr, c.y + lx * sr + ly * cr));
        }
        painter.add(egui::Shape::line(pts, Stroke::new((1.5 * sc).max(0.8), strand)));
    }
    painter.circle_stroke(c, r, Stroke::new((1.8 * sc).max(0.9), strand));

    // Wiggly orange yarn thread looping playfully across Mochi's belly & paws!
    let mut thread = vec![[134.0, 182.0]];
    cubic(
        [134.0, 182.0],
        [102.0, 232.0 + jiggle],
        [188.0, 266.0 - jiggle],
        [258.0, 234.0 + jiggle * 0.6],
        16,
        &mut thread,
    );
    let scr: Vec<Pos2> = thread.iter().map(|&[x, y]| to_body(x, y)).collect();
    painter.add(egui::Shape::line(scr, Stroke::new((2.2 * sc).max(1.0), orange)));
}

/// Image 9: Wide soft white-blue toilet paper wrap snugly around Mochi's belly + trailing roll on the right!
fn paint_toilet_paper_wrap(
    painter: &egui::Painter,
    to_body: &impl Fn(f32, f32) -> Pos2,
    to_screen_raw: &impl Fn(f32, f32) -> Pos2,
    sc: f32,
    p: f32,
) {
    let a = if p < 0.14 {
        theme::smootherstep(p / 0.14)
    } else if p > 0.84 {
        1.0 - theme::smootherstep((p - 0.84) / 0.16)
    } else {
        1.0
    };
    if a <= 0.02 {
        return;
    }
    let paper = Color32::from_rgba_unmultiplied(242, 248, 255, (246.0 * a) as u8);
    let shade = Color32::from_rgba_unmultiplied(204, 220, 240, (235.0 * a) as u8);
    let edge = Color32::from_rgba_unmultiplied(156, 178, 206, (220.0 * a) as u8);
    let core = Color32::from_rgba_unmultiplied(152, 168, 190, (235.0 * a) as u8);

    // Trailing ribbon connecting Mochi's wrap to the toilet paper roll on the right
    let roll_x = 342.0 + 10.0 * (p * PI).sin();
    let ribbon = vec![
        to_body(288.0, 206.0),
        to_screen_raw(roll_x - 10.0, 224.0),
        to_screen_raw(roll_x - 12.0, 256.0),
        to_body(282.0, 246.0),
    ];
    painter.add(egui::Shape::convex_polygon(ribbon.clone(), shade, Stroke::NONE));
    painter.add(egui::Shape::closed_line(ribbon, Stroke::new(0.85, edge)));

    // 3D toilet paper roll sitting on the right
    let rc = to_screen_raw(roll_x, 242.0);
    let roll_rect = Rect::from_center_size(rc + vec2(8.0 * sc, 0.0), vec2(26.0 * sc, 34.0 * sc));
    painter.rect_filled(roll_rect, 4.0 * sc, paper);
    painter.rect_stroke(roll_rect, 4.0 * sc, Stroke::new(1.0, edge), StrokeKind::Middle);
    paint_ellipse_filled(painter, rc - vec2(4.0 * sc, 0.0), 10.0 * sc, 17.0 * sc, shade);
    paint_ellipse_stroke(painter, rc - vec2(4.0 * sc, 0.0), 10.0 * sc, 17.0 * sc, Stroke::new(1.0, edge));
    paint_ellipse_filled(painter, rc - vec2(4.0 * sc, 0.0), 4.0 * sc, 7.2 * sc, core);

    // Wide sushi-roll paper band wrapped snugly around Mochi's torso
    let band = vec![
        to_body(114.0, 194.0),
        to_body(306.0, 190.0),
        to_body(300.0, 252.0),
        to_body(122.0, 254.0),
    ];
    painter.add(egui::Shape::convex_polygon(band.clone(), paper, Stroke::NONE));
    // Soft shadow fold across bottom of wrap + perforation lines
    let fold = vec![
        to_body(120.0, 232.0),
        to_body(302.0, 228.0),
        to_body(300.0, 252.0),
        to_body(122.0, 254.0),
    ];
    painter.add(egui::Shape::convex_polygon(fold, shade, Stroke::NONE));
    painter.line_segment([to_body(116.0, 214.0), to_body(304.0, 210.0)], Stroke::new(0.9, edge));
    painter.add(egui::Shape::closed_line(band, Stroke::new((1.4 * sc).max(0.85), edge)));
}

/// Image 10 (Back layer): Rippling sky-blue tear puddle pooling beneath Mochi during `WaterfallCry`.
fn paint_waterfall_puddle(painter: &egui::Painter, to_screen_raw: &impl Fn(f32, f32) -> Pos2, sc: f32, p: f32, t: f32) {
    let grow = if p < 0.20 {
        theme::smootherstep(p / 0.20)
    } else if p > 0.84 {
        1.0 - theme::smootherstep((p - 0.84) / 0.16)
    } else {
        1.0
    };
    if grow <= 0.02 {
        return;
    }
    let ripple = 1.0 + 0.04 * (t * 8.0).sin();
    let c = to_screen_raw(210.0, 260.0);
    let rx = 128.0 * sc * grow * ripple;
    let ry = 18.0 * sc * grow;
    paint_ellipse_filled(painter, c, rx * 1.08, ry * 1.18, Color32::from_rgba_unmultiplied(64, 196, 255, (72.0 * grow) as u8));
    paint_ellipse_filled(painter, c, rx, ry, Color32::from_rgba_unmultiplied(72, 206, 255, (215.0 * grow) as u8));
    paint_ellipse_stroke(painter, c, rx * 0.72, ry * 0.62, Stroke::new(1.0, Color32::from_rgba_unmultiplied(216, 246, 255, (185.0 * grow) as u8)));
}

/// Image 10 (Front layer): Twin rushing sky-blue tear waterfalls pouring straight down from both eyes!
fn paint_waterfall_streams(
    painter: &egui::Painter,
    to_face: &impl Fn(f32, f32) -> Pos2,
    to_screen_raw: &impl Fn(f32, f32) -> Pos2,
    sc: f32,
    p: f32,
    t: f32,
) {
    let a = if p < 0.14 {
        theme::smootherstep(p / 0.14)
    } else if p > 0.84 {
        1.0 - theme::smootherstep((p - 0.84) / 0.16)
    } else {
        1.0
    };
    if a <= 0.02 {
        return;
    }
    let stream_col = Color32::from_rgba_unmultiplied(74, 204, 255, (225.0 * a) as u8);
    let foam_col = Color32::from_rgba_unmultiplied(212, 246, 255, (215.0 * a) as u8);
    let wave = (t * 14.0).sin() * 2.0;

    for (ex, ey, bot_x) in [(162.0f32, 168.0f32, 152.0f32), (248.0, 157.0, 260.0)] {
        let top_l = to_face(ex - 11.0, ey);
        let top_r = to_face(ex + 11.0, ey);
        let bot_l = to_screen_raw(bot_x - 16.0 + wave, 260.0);
        let bot_r = to_screen_raw(bot_x + 16.0 + wave, 260.0);
        painter.add(egui::Shape::convex_polygon(vec![top_l, top_r, bot_r, bot_l], stream_col, Stroke::NONE));
        // Animated rushing vertical white foam streaks inside each waterfall
        for k in 0..2 {
            let phase = (t * 2.8 + k as f32 * 0.5).fract();
            let s0 = top_l.lerp(top_r, 0.32 + k as f32 * 0.36);
            let s1 = bot_l.lerp(bot_r, 0.32 + k as f32 * 0.36);
            let p0 = s0.lerp(s1, phase * 0.72);
            let p1 = s0.lerp(s1, (phase * 0.72 + 0.24).min(1.0));
            painter.line_segment([p0, p1], Stroke::new((2.4 * sc).max(0.95), foam_col));
        }
    }
}

/// Image 11: Delicious golden cheesy pepperoni pizza slice held in Mochi's paws while munching!
fn paint_eat_pizza(painter: &egui::Painter, to_body: &impl Fn(f32, f32) -> Pos2, sc: f32, p: f32, t: f32) {
    let a = if p < 0.12 {
        theme::smootherstep(p / 0.12)
    } else if p > 0.86 {
        1.0 - theme::smootherstep((p - 0.86) / 0.14)
    } else {
        1.0
    };
    if a <= 0.02 {
        return;
    }
    let munch_y = (t * 7.2).sin().max(0.0) * 3.5;
    let ox = 178.0;
    let oy = 216.0 - munch_y;
    let cheese = Color32::from_rgba_unmultiplied(255, 194, 46, (250.0 * a) as u8);
    let crust = Color32::from_rgba_unmultiplied(228, 134, 34, (250.0 * a) as u8);
    let pep = Color32::from_rgba_unmultiplied(228, 56, 64, (245.0 * a) as u8);
    let edge = Color32::from_rgba_unmultiplied(186, 102, 20, (220.0 * a) as u8);

    // Golden triangular pizza slice tilted slightly toward Mochi's mouth
    let slice = vec![
        to_body(ox - 34.0, oy - 22.0),
        to_body(ox + 26.0, oy - 30.0),
        to_body(ox + 2.0, oy + 32.0),
    ];
    painter.add(egui::Shape::convex_polygon(slice.clone(), cheese, Stroke::NONE));
    painter.add(egui::Shape::closed_line(slice, Stroke::new((1.5 * sc).max(0.85), edge)));

    // Crispy golden crust bar along the upper edge
    painter.line_segment(
        [to_body(ox - 35.0, oy - 22.0), to_body(ox + 27.0, oy - 30.0)],
        Stroke::new((9.5 * sc).max(2.6), crust),
    );
    // Cute round red pepperoni dots
    for (px, py, pr) in [(-4.0f32, -8.0f32, 7.2f32), (10.0, -14.0, 5.8), (2.0, 8.0, 5.5)] {
        painter.circle_filled(to_body(ox + px, oy + py), (pr * sc).max(1.6), pep);
    }
    // Cute dark nibble bite mark appearing on the top-right corner once Mochi starts chewing (`p > 0.35`)
    if p > 0.35 {
        let bite_r = (11.0 * sc * ((p - 0.35) / 0.25).clamp(0.4, 1.0)).max(2.2);
        painter.circle_filled(to_body(ox + 22.0, oy - 24.0), bite_r, Color32::from_rgba_unmultiplied(4, 5, 12, (250.0 * a) as u8));
    }
    // Cute tiny paws gripping both sides of the pizza slice
    paint_paw(painter, to_body(ox - 28.0, oy + 4.0), sc * 0.78, 0.92, hex(0xFFD046), hex(0xFFF2D6), a);
    paint_paw(painter, to_body(ox + 18.0, oy + 2.0), sc * 0.78, 0.92, hex(0xFFD046), hex(0xFFF2D6), a);
}

/// Helper envelope for smooth C2 prop fade-in & fade-out.
fn prop_alpha(p: f32) -> f32 {
    if p < 0.12 {
        theme::smootherstep(p / 0.12)
    } else if p > 0.86 {
        1.0 - theme::smootherstep((p - 0.86) / 0.14)
    } else {
        1.0
    }
}

/// Helper: Paint a crisp 4-point white twinkle sparkle at screen position `c`.
fn paint_four_point_sparkle(painter: &egui::Painter, c: Pos2, r: f32, col: Color32) {
    let inner = r * 0.28;
    let pts = vec![
        c + vec2(0.0, -r),
        c + vec2(inner, -inner),
        c + vec2(r, 0.0),
        c + vec2(inner, inner),
        c + vec2(0.0, r),
        c + vec2(-inner, inner),
        c + vec2(-r, 0.0),
        c + vec2(-inner, -inner),
    ];
    painter.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
}

/// Image 3: Christmas Tree Mochi — blinking multicolor fairy lights draped over Mochi's round body,
/// coiled spring wire on head holding a bouncing golden 5-point star, and twinkling white sparkles!
fn paint_christmas_tree(
    painter: &egui::Painter,
    to_body: &impl Fn(f32, f32) -> Pos2,
    to_head: &impl Fn(f32, f32) -> Pos2,
    sc: f32,
    p: f32,
    t: f32,
) {
    let a = prop_alpha(p);
    if a <= 0.02 {
        return;
    }
    let sway = (t * 4.8).sin();
    let star_dx = sway * 7.5;
    let star_dy = (t * 9.6).cos() * 2.5;

    // 1. Coiled spring wire rising from Mochi's crown up to the bouncing star
    let mut spring_pts = Vec::with_capacity(20);
    for i in 0..=18 {
        let u = i as f32 / 18.0;
        let loop_x = (u * TAU * 1.55).sin() * 9.5 * (1.0 - 0.25 * u) + star_dx * u;
        let sx = 212.0 + loop_x;
        let sy = 109.0 - u * 44.0 + star_dy * u;
        spring_pts.push(to_head(sx, sy));
    }
    painter.add(egui::Shape::line(
        spring_pts,
        Stroke::new((3.2 * sc).max(1.1), Color32::from_rgba_unmultiplied(192, 186, 178, (235.0 * a) as u8)),
    ));

    // 2. Golden 5-point bouncing star topper with soft warm glow
    let star_c = to_head(212.0 + star_dx, 61.0 + star_dy);
    let star_r_out = (20.5 * sc).max(4.8);
    let star_r_in = star_r_out * 0.48;
    let star_rot = -PI * 0.5 + sway * 0.14;
    let mut star_pts = Vec::with_capacity(10);
    for i in 0..10 {
        let ang = star_rot + i as f32 * PI / 5.0;
        let r = if i % 2 == 0 { star_r_out } else { star_r_in };
        star_pts.push(star_c + vec2(ang.cos() * r, ang.sin() * r));
    }
    let star_pulse = 0.78 + 0.22 * (t * 6.0).sin();
    painter.circle_filled(
        star_c,
        star_r_out * 1.35,
        Color32::from_rgba_unmultiplied(255, 224, 112, (82.0 * a * star_pulse) as u8),
    );
    paint_center_fan(
        painter,
        star_c,
        &star_pts,
        Color32::from_rgba_unmultiplied(255, 218, 96, (250.0 * a) as u8),
    );
    painter.add(egui::Shape::closed_line(
        star_pts,
        Stroke::new((1.4 * sc).max(0.75), Color32::from_rgba_unmultiplied(255, 245, 198, (220.0 * a) as u8)),
    ));

    // 3. Multicolor blinking fairy-light bulbs draped across Mochi's round black silhouette
    const BULBS: &[(f32, f32, u8)] = &[
        (178.0, 114.0, 0), // coral-red near left ear
        (224.0, 110.0, 1), // butter-yellow crown
        (134.0, 140.0, 2), // lime left temple
        (124.0, 168.0, 1), // yellow left cheek
        (286.0, 164.0, 2), // lime right cheek
        (288.0, 190.0, 0), // coral-red right shoulder
        (166.0, 206.0, 2), // lime belly-left
        (246.0, 202.0, 1), // yellow belly-right
        (136.0, 224.0, 0), // coral-red lower-left
        (206.0, 228.0, 0), // coral-red center-belly
        (274.0, 222.0, 2), // lime lower-right
        (152.0, 248.0, 2), // lime base-left
        (246.0, 246.0, 2), // lime base-right
        (292.0, 244.0, 1), // yellow bottom-right
    ];
    let palette = [hex(0xFF7B6B), hex(0xFFE580), hex(0xC8F568)];
    for (idx, &(bx, by, ci)) in BULBS.iter().enumerate() {
        let blink = 0.42 + 0.58 * (0.5 + 0.5 * (t * 5.2 + idx as f32 * 0.95).sin());
        let col = palette[ci as usize];
        let pos = to_body(bx, by);
        let r = (5.4 * sc).max(1.5);
        painter.circle_filled(pos, r * (2.1 + 0.45 * blink), theme::with_alpha(col, 0.34 * a * blink));
        painter.circle_filled(pos, r, theme::with_alpha(col, (0.68 + 0.32 * blink) * a));
        painter.circle_filled(pos + vec2(-r * 0.25, -r * 0.25), (r * 0.35).max(0.6), theme::with_alpha(Color32::WHITE, 0.78 * a * blink));
    }

    // 4. Crisp white 4-point twinkling sparkles flanking Mochi
    for (idx, &(sx, sy, base_r)) in [(100.0f32, 134.0f32, 9.5f32), (316.0, 174.0, 10.0), (328.0, 200.0, 7.5)].iter().enumerate() {
        let tw = 0.55 + 0.45 * (t * 4.4 + idx as f32 * 2.1).sin();
        paint_four_point_sparkle(
            painter,
            to_body(sx, sy),
            (base_r * sc * tw).max(2.0),
            Color32::from_rgba_unmultiplied(255, 255, 255, (235.0 * a * tw) as u8),
        );
    }
}

/// Image 4: Cozy striped warm knit scarf wrapped high and snug around Mochi's cheeks & neck
/// with a hanging striped scarf tail + rounded fringe tassels, leaving big curious eyes peeking above!
fn paint_cozy_scarf(painter: &egui::Painter, to_body: &impl Fn(f32, f32) -> Pos2, sc: f32, p: f32, t: f32) {
    let a = prop_alpha(p);
    if a <= 0.02 {
        return;
    }
    let sway = (t * 2.4).sin() * 2.2;
    let terracotta = Color32::from_rgba_unmultiplied(217, 104, 58, (250.0 * a) as u8);
    let warm_orange = Color32::from_rgba_unmultiplied(242, 153, 74, (250.0 * a) as u8);
    let golden_peach = Color32::from_rgba_unmultiplied(246, 190, 115, (250.0 * a) as u8);
    let edge = Color32::from_rgba_unmultiplied(150, 62, 32, (220.0 * a) as u8);
    let stripes = [golden_peach, warm_orange, terracotta, warm_orange, golden_peach, warm_orange, terracotta, warm_orange, terracotta];

    // 1. Dangling striped scarf tail hanging down center-right with cute rounded fringe tassels
    let tail_top_y = 216.0;
    let tail_bot_y = 259.0;
    let tail_l = 202.0 + sway * 0.4;
    let tail_r = 258.0 + sway;
    let tail_rows = 5;
    for r in 0..tail_rows {
        let u0 = r as f32 / tail_rows as f32;
        let u1 = (r + 1) as f32 / tail_rows as f32;
        let y0 = tail_top_y + (tail_bot_y - tail_top_y) * u0;
        let y1 = tail_top_y + (tail_bot_y - tail_top_y) * u1;
        let dx0 = u0 * 5.0 + sway * u0;
        let dx1 = u1 * 5.0 + sway * u1;
        let quad_pts = vec![
            to_body(tail_l + dx0, y0),
            to_body(tail_r + dx0, y0),
            to_body(tail_r + dx1, y1),
            to_body(tail_l + dx1, y1),
        ];
        painter.add(egui::Shape::convex_polygon(quad_pts, stripes[(r + 1) % stripes.len()], Stroke::NONE));
    }
    let tail_outline = vec![
        to_body(tail_l, tail_top_y),
        to_body(tail_r, tail_top_y),
        to_body(tail_r + 5.0 + sway, tail_bot_y),
        to_body(tail_l + 5.0 + sway, tail_bot_y),
    ];
    painter.add(egui::Shape::closed_line(tail_outline, Stroke::new((1.4 * sc).max(0.8), edge)));
    // 4 cute rounded fringe tassels along the bottom of the hanging scarf tail
    for k in 0..4 {
        let fx = tail_l + 10.0 + k as f32 * 14.5 + sway;
        let fc = to_body(fx, tail_bot_y + 4.5);
        paint_ellipse_filled(painter, fc, (4.8 * sc).max(1.4), (7.0 * sc).max(2.0), warm_orange);
    }

    // 2. Main thick snug knit wrap hugging Mochi's lower cheeks and neck (`y = 178..224`)
    let segs = stripes.len();
    let x_start = 112.0f32;
    let x_end = 308.0f32;
    let top_y = |u: f32| -> f32 {
        // Slightly dips at center beneath the big eyes (`u = 0.5`) and rises snugly around outer cheeks!
        177.0 + 11.0 * (u * PI).sin()
    };
    let bot_y = |u: f32| -> f32 { 216.0 + 13.0 * (u * PI).sin() };
    for i in 0..segs {
        let u0 = i as f32 / segs as f32;
        let u1 = (i + 1) as f32 / segs as f32;
        let x0 = x_start + (x_end - x_start) * u0;
        let x1 = x_start + (x_end - x_start) * u1;
        let patch = vec![
            to_body(x0, top_y(u0)),
            to_body(x1, top_y(u1)),
            to_body(x1, bot_y(u1)),
            to_body(x0, bot_y(u0)),
        ];
        painter.add(egui::Shape::convex_polygon(patch, stripes[i], Stroke::NONE));
    }
    // Crisp continuous scarf outline
    let mut ring = Vec::with_capacity(segs * 2 + 2);
    for i in 0..=segs {
        let u = i as f32 / segs as f32;
        ring.push(to_body(x_start + (x_end - x_start) * u, top_y(u)));
    }
    for i in (0..=segs).rev() {
        let u = i as f32 / segs as f32;
        ring.push(to_body(x_start + (x_end - x_start) * u, bot_y(u)));
    }
    painter.add(egui::Shape::closed_line(ring, Stroke::new((1.6 * sc).max(0.85), edge)));

    // 3. Cute warm terracotta accent dots floating near the scarf cheeks (matching Image 4)
    for &(dx, dy, dr) in [(112.0f32, 134.0f32, 4.2f32), (98.0, 174.0, 3.6), (318.0, 168.0, 3.8)].iter() {
        painter.circle_filled(to_body(dx, dy), (dr * sc).max(1.1), terracotta);
    }
}

/// Image 5: Deadpan wide-eyed Mochi casually holding a gleaming cartoon kitchen knife!
fn paint_hold_knife(painter: &egui::Painter, to_body: &impl Fn(f32, f32) -> Pos2, sc: f32, p: f32, t: f32) {
    let a = prop_alpha(p);
    if a <= 0.02 {
        return;
    }
    let tilt = (t * 3.4).sin() * 3.5;
    let pivot = [186.0f32, 224.0f32];
    let pt = |x: f32, y: f32| -> Pos2 {
        let r = rotate_around([x, y], pivot, tilt);
        to_body(r[0], r[1])
    };

    let ink = Color32::from_rgba_unmultiplied(12, 12, 20, (252.0 * a) as u8);
    let blade_col = Color32::from_rgba_unmultiplied(245, 248, 255, (250.0 * a) as u8);
    let heel_col = Color32::from_rgba_unmultiplied(134, 140, 156, (245.0 * a) as u8);
    let glint_col = Color32::from_rgba_unmultiplied(255, 255, 255, (230.0 * a) as u8);

    // 1. Rounded matte-black handle pointing down-left with small white rivet dot
    painter.line_segment([pt(132.0, 240.0), pt(186.0, 222.0)], Stroke::new((15.5 * sc).max(4.0), ink));
    painter.line_segment(
        [pt(136.0, 236.0), pt(164.0, 226.0)],
        Stroke::new((2.2 * sc).max(0.8), Color32::from_rgba_unmultiplied(255, 255, 255, (180.0 * a) as u8)),
    );
    painter.circle_filled(pt(134.0, 240.0), (3.4 * sc).max(1.0), Color32::from_rgba_unmultiplied(255, 255, 255, (235.0 * a) as u8));

    // 2. Gleaming curved cartoon blade sweeping up-right from Mochi's chest
    let blade_pts = vec![
        pt(184.0, 214.0),
        pt(304.0, 162.0),
        pt(276.0, 198.0),
        pt(236.0, 224.0),
        pt(196.0, 242.0),
    ];
    painter.add(egui::Shape::convex_polygon(blade_pts.clone(), blade_col, Stroke::NONE));
    // Darker slate-grey heel bevel triangle near the handle (matching Image 5)
    let heel_pts = vec![pt(184.0, 214.0), pt(232.0, 194.0), pt(212.0, 235.0), pt(196.0, 242.0)];
    painter.add(egui::Shape::convex_polygon(heel_pts, heel_col, Stroke::NONE));
    // Bold crisp comic outline
    painter.add(egui::Shape::closed_line(blade_pts, Stroke::new((3.4 * sc).max(1.2), ink)));

    // Animated diagonal metallic shine glint travelling along the blade
    let glint_u = (t * 0.95).fract();
    if glint_u < 0.55 {
        let k = glint_u / 0.55;
        let gx = 205.0 + k * 78.0;
        let gy = 216.0 - k * 42.0;
        painter.line_segment([pt(gx - 8.0, gy + 10.0), pt(gx + 10.0, gy - 12.0)], Stroke::new((3.2 * sc).max(1.0), glint_col));
    }

    // 3. Cute dark front paw gripping the knife handle
    paint_paw(painter, pt(168.0, 228.0), sc * 0.85, 0.95, Color32::WHITE, hex(0xF4ECFF), a);
}

/// Image 6 (Back layer): Umbrella vertical shaft, curved white J-hook handle & gentle floor water ripples.
fn paint_rain_umbrella_back(
    painter: &egui::Painter,
    to_body: &impl Fn(f32, f32) -> Pos2,
    to_screen_raw: &impl Fn(f32, f32) -> Pos2,
    sc: f32,
    p: f32,
    t: f32,
) {
    let a = prop_alpha(p);
    if a <= 0.02 {
        return;
    }
    let ink = Color32::from_rgba_unmultiplied(238, 244, 255, (220.0 * a) as u8);
    let ripple_col = Color32::from_rgba_unmultiplied(150, 215, 255, (145.0 * a) as u8);

    // Subtle rain puddle ripples right under Mochi's feet on the toolbar edge
    for k in 0..2 {
        let ph = (t * 0.9 + k as f32 * 0.5).fract();
        let rx = (48.0 + 62.0 * ph) * sc;
        let ry = (5.0 + 4.5 * ph) * sc;
        paint_ellipse_stroke(
            painter,
            to_screen_raw(210.0, 260.0),
            rx,
            ry,
            Stroke::new(1.0, theme::with_alpha(ripple_col, (1.0 - ph) * 0.8)),
        );
    }

    // Umbrella shaft rising cleanly behind Mochi's left ear up to the canopy peak
    painter.line_segment([to_body(166.0, 232.0), to_body(210.0, 74.0)], Stroke::new((3.4 * sc).max(1.1), ink));

    // Classic curved white J-hook umbrella handle sticking out beside Mochi's left paw
    let mut hook = vec![[166.0, 230.0]];
    cubic([166.0, 230.0], [160.0, 252.0], [134.0, 250.0], [138.0, 228.0], 10, &mut hook);
    let hook_scr: Vec<Pos2> = hook.iter().map(|&[x, y]| to_body(x, y)).collect();
    painter.add(egui::Shape::line(hook_scr.clone(), Stroke::new((7.2 * sc).max(2.3), Color32::from_rgba_unmultiplied(16, 18, 30, (235.0 * a) as u8))));
    painter.add(egui::Shape::line(hook_scr, Stroke::new((3.8 * sc).max(1.2), Color32::from_rgba_unmultiplied(248, 250, 255, (245.0 * a) as u8))));
}

/// Image 6 (Front layer): Wide translucent white umbrella canopy dome overhead + falling animated raindrops & splashes!
fn paint_rain_umbrella_front(
    painter: &egui::Painter,
    to_body: &impl Fn(f32, f32) -> Pos2,
    to_screen_raw: &impl Fn(f32, f32) -> Pos2,
    sc: f32,
    p: f32,
    t: f32,
) {
    let a = prop_alpha(p);
    if a <= 0.02 {
        return;
    }
    let canopy_fill = Color32::from_rgba_unmultiplied(245, 250, 255, (218.0 * a) as u8);
    let canopy_edge = Color32::from_rgba_unmultiplied(22, 26, 40, (245.0 * a) as u8);
    let rib_col = Color32::from_rgba_unmultiplied(40, 46, 66, (190.0 * a) as u8);

    // 1. Wide curved umbrella canopy arching comfortably above Mochi's ears
    let mut dome = vec![[92.0, 128.0]];
    cubic([92.0, 128.0], [124.0, 62.0], [186.0, 48.0], [210.0, 48.0], 10, &mut dome);
    cubic([210.0, 48.0], [234.0, 48.0], [296.0, 62.0], [328.0, 128.0], 10, &mut dome);
    // Scalloped underside rim
    quad([328.0, 128.0], [286.0, 112.0], [248.0, 122.0], 6, &mut dome);
    quad([248.0, 122.0], [210.0, 108.0], [172.0, 122.0], 6, &mut dome);
    quad([172.0, 122.0], [134.0, 112.0], [92.0, 128.0], 6, &mut dome);
    let dome_scr: Vec<Pos2> = dome.iter().map(|&[x, y]| to_body(x, y)).collect();
    paint_center_fan(painter, to_body(210.0, 92.0), &dome_scr, canopy_fill);
    painter.add(egui::Shape::closed_line(dome_scr, Stroke::new((2.6 * sc).max(1.0), canopy_edge)));

    // Ferrule tip at top of umbrella + ribs curving down to the scallop points
    painter.line_segment([to_body(210.0, 48.0), to_body(210.0, 34.0)], Stroke::new((3.4 * sc).max(1.1), canopy_edge));
    for &(rx, ry) in &[(172.0f32, 122.0f32), (248.0, 122.0)] {
        let mut rib = vec![[210.0, 48.0]];
        quad([210.0, 48.0], [210.0 + (rx - 210.0) * 0.72, 76.0], [rx, ry], 7, &mut rib);
        painter.add(egui::Shape::line(
            rib.iter().map(|&[x, y]| to_body(x, y)).collect(),
            Stroke::new((1.8 * sc).max(0.8), rib_col),
        ));
    }

    // 2. Animated slanted falling raindrops + tiny bounce splashes off the canopy
    let drop_col = Color32::from_rgba_unmultiplied(166, 224, 255, (215.0 * a) as u8);
    const DROPS: &[(f32, f32, f32)] = &[
        (74.0, 0.00, 1.05),
        (96.0, 0.38, 0.92),
        (120.0, 0.72, 1.10),
        (158.0, 0.16, 0.96),
        (258.0, 0.54, 1.02),
        (298.0, 0.24, 0.90),
        (326.0, 0.66, 1.08),
        (346.0, 0.88, 0.98),
    ];
    for &(dx, phase_off, speed) in DROPS {
        let f = (t * 1.45 * speed + phase_off).fract();
        let x = dx - f * 18.0;
        let y_top = 18.0 + f * 238.0;
        // Stop middle raindrops right on the umbrella canopy and emit a tiny bounce dot!
        let under_canopy = x > 106.0 && x < 314.0;
        if under_canopy && y_top > 64.0 {
            let splash_f = ((y_top - 64.0) / 48.0).clamp(0.0, 1.0);
            if splash_f < 0.75 {
                let sa = (1.0 - splash_f / 0.75) * a;
                let canopy_y = 54.0 + ((x - 210.0) / 112.0).powi(2) * 58.0;
                painter.circle_filled(
                    to_body(x - splash_f * 10.0, canopy_y - (splash_f * PI).sin() * 12.0),
                    (2.8 * sc).max(0.9),
                    Color32::from_rgba_unmultiplied(215, 244, 255, (200.0 * sa) as u8),
                );
            }
            continue;
        }
        let p0 = to_screen_raw(x, y_top);
        let p1 = to_screen_raw(x - 4.0, y_top + 18.0);
        painter.line_segment([p0, p1], Stroke::new((2.2 * sc).max(0.85), drop_col));
    }
}

/// Image 7: Confused Mochi — white comic bubble containing an animated tangled black scribble knot
/// overhead + two angled 3D-comic white-with-black-ink exclamation marks (`!`) to the left!
fn paint_confused_fx(
    painter: &egui::Painter,
    to_head: &impl Fn(f32, f32) -> Pos2,
    to_screen_raw: &impl Fn(f32, f32) -> Pos2,
    sc: f32,
    p: f32,
    t: f32,
) {
    let a = prop_alpha(p);
    if a <= 0.02 {
        return;
    }
    let ink = Color32::from_rgba_unmultiplied(16, 16, 22, (245.0 * a) as u8);
    let white = Color32::from_rgba_unmultiplied(255, 255, 255, (248.0 * a) as u8);
    let pop = theme::smootherstep((p / 0.18).min(1.0));
    let bob = (t * 4.5).sin() * 2.5;

    // 1. White comic thought/speech bubble above Mochi's head
    let bc = to_head(236.0, 74.0 + bob);
    let brx = 42.0 * sc * pop;
    let bry = 33.0 * sc * pop;
    // Pointer tail curving down toward Mochi
    let tail_pts = vec![
        bc + vec2(-brx * 0.25, bry * 0.80),
        bc + vec2(-brx * 0.36, bry * 1.42),
        bc + vec2(brx * 0.14, bry * 0.88),
    ];
    painter.add(egui::Shape::convex_polygon(tail_pts.clone(), white, Stroke::NONE));
    painter.add(egui::Shape::line(tail_pts, Stroke::new((2.2 * sc).max(0.95), ink)));
    paint_ellipse_filled(painter, bc, brx, bry, white);
    paint_ellipse_stroke(painter, bc, brx, bry, Stroke::new((2.2 * sc).max(0.95), ink));

    // Animated tangled dark scribble knot inside the bubble (classic anime/comic confusion spiral!)
    let boil = (t * 6.0).floor() * 0.7;
    let mut knot = Vec::with_capacity(42);
    for i in 0..=40 {
        let u = i as f32 / 40.0 * TAU * 3.0;
        let kx = ((u * 1.15 + boil).cos() * 0.62 + (u * 2.3 - boil * 0.6).sin() * 0.38) * brx * 0.68;
        let ky = ((u * 1.35 + boil * 0.5).sin() * 0.62 + (u * 2.6 + boil).cos() * 0.34) * bry * 0.64;
        knot.push(bc + vec2(kx, ky));
    }
    painter.add(egui::Shape::line(knot, Stroke::new((1.9 * sc).max(0.85), ink)));

    // 2. Two bold angled comic exclamation marks (`!`) popping to the left of Mochi (matching Image 7)
    let jolt = (t * 10.0).sin() * 2.0;
    // Upper diagonal `!`
    let ex1 = vec![
        to_screen_raw(78.0 + jolt, 134.0),
        to_screen_raw(94.0 + jolt, 122.0),
        to_screen_raw(122.0 + jolt, 166.0),
        to_screen_raw(114.0 + jolt, 172.0),
    ];
    painter.add(egui::Shape::convex_polygon(ex1.clone(), white, Stroke::NONE));
    painter.add(egui::Shape::closed_line(ex1, Stroke::new((2.0 * sc).max(0.9), ink)));
    let dot1 = Rect::from_center_size(to_screen_raw(124.0 + jolt, 178.0), vec2((10.0 * sc).max(2.6), (10.0 * sc).max(2.6)));
    painter.rect_filled(dot1, 1.5, white);
    painter.rect_stroke(dot1, 1.5, Stroke::new((1.8 * sc).max(0.85), ink), StrokeKind::Middle);

    // Lower flatter `!`
    let ex2 = vec![
        to_screen_raw(68.0 - jolt * 0.6, 178.0),
        to_screen_raw(72.0 - jolt * 0.6, 192.0),
        to_screen_raw(110.0 - jolt * 0.6, 194.0),
        to_screen_raw(110.0 - jolt * 0.6, 184.0),
    ];
    painter.add(egui::Shape::convex_polygon(ex2.clone(), white, Stroke::NONE));
    painter.add(egui::Shape::closed_line(ex2, Stroke::new((2.0 * sc).max(0.9), ink)));
    let dot2 = Rect::from_center_size(to_screen_raw(118.0 - jolt * 0.6, 190.0), vec2((8.0 * sc).max(2.2), (8.0 * sc).max(2.2)));
    painter.rect_filled(dot2, 1.5, white);
    painter.rect_stroke(dot2, 1.5, Stroke::new((1.8 * sc).max(0.85), ink), StrokeKind::Middle);
}

/// Image 8: Low-Battery exhausted Mochi — tired under-eye shadows, stray disheveled fur tufts,
/// and a blinking crimson-red 1-bar horizontal battery icon floating overhead!
fn paint_low_battery_fx(
    painter: &egui::Painter,
    to_body: &impl Fn(f32, f32) -> Pos2,
    to_face: &impl Fn(f32, f32) -> Pos2,
    to_screen_raw: &impl Fn(f32, f32) -> Pos2,
    sc: f32,
    p: f32,
    t: f32,
) {
    let a = prop_alpha(p);
    if a <= 0.02 {
        return;
    }

    // 1. Subtle exhausted dark under-eye rings beneath Mochi's wide tired eyes
    let bag_col = Color32::from_rgba_unmultiplied(78, 82, 108, (145.0 * a) as u8);
    paint_ellipse_filled(painter, to_face(163.0, 175.0), 14.0 * sc, 4.2 * sc, bag_col);
    paint_ellipse_filled(painter, to_face(246.0, 165.0), 14.0 * sc, 4.2 * sc, bag_col);

    // 2. Tiny stray frizzy fur tufts poking off Mochi's flattened back/head (matching Image 8)
    let tuft_col = Color32::from_rgba_unmultiplied(236, 232, 248, (205.0 * a) as u8);
    for (p0, p1, p2) in [
        ([136.0, 134.0], [128.0, 124.0], [122.0, 126.0]),
        ([196.0, 110.0], [198.0, 96.0], [206.0, 95.0]),
        ([274.0, 124.0], [282.0, 112.0], [290.0, 114.0]),
    ] {
        let mut pts = vec![p0];
        quad(p0, p1, p2, 5, &mut pts);
        painter.add(egui::Shape::line(
            pts.iter().map(|&[x, y]| to_body(x, y)).collect(),
            Stroke::new((2.4 * sc).max(0.95), tuft_col),
        ));
    }

    // 3. Horizontal Low-Battery Icon floating above Mochi's head with blinking red 1-bar charge!
    let float_y = 86.0 + (t * 2.2).sin() * 3.0;
    let bc = to_screen_raw(210.0, float_y);
    let bw = 82.0 * sc;
    let bh = 40.0 * sc;
    let body_r = Rect::from_center_size(bc, vec2(bw, bh));
    let casing_fill = Color32::from_rgba_unmultiplied(245, 232, 198, (238.0 * a) as u8);
    let casing_stroke = Color32::from_rgba_unmultiplied(36, 30, 26, (250.0 * a) as u8);

    // Outer white contrast halo so dark casing reads cleanly on dark Muziz toolbar
    painter.rect_stroke(
        body_r.expand(1.2),
        (6.0 * sc).max(2.2),
        Stroke::new(1.5, Color32::from_rgba_unmultiplied(255, 255, 255, (140.0 * a) as u8)),
        StrokeKind::Outside,
    );
    painter.rect_filled(body_r, (6.0 * sc).max(2.2), casing_fill);
    painter.rect_stroke(body_r, (6.0 * sc).max(2.2), Stroke::new((4.0 * sc).max(1.4), casing_stroke), StrokeKind::Middle);

    // Positive battery terminal nub on the right side
    let nub = Rect::from_min_size(
        pos2(body_r.right() + 0.5, body_r.center().y - bh * 0.24),
        vec2((8.0 * sc).max(2.4), bh * 0.48),
    );
    painter.rect_filled(nub, (2.2 * sc).max(1.0), casing_stroke);

    // Flashing crimson-red low-power bar inside the left slot (blinks rhythmically at ~2 Hz!)
    let blink_on = (t * 2.4).fract() < 0.62;
    let bar_alpha = if blink_on { 1.0 } else { 0.16 };
    let pad = (5.5 * sc).max(1.8);
    let bar_r = Rect::from_min_max(
        pos2(body_r.left() + pad, body_r.top() + pad),
        pos2(body_r.left() + pad + bw * 0.18, body_r.bottom() - pad),
    );
    painter.rect_filled(
        bar_r,
        (2.0 * sc).max(0.8),
        Color32::from_rgba_unmultiplied(208, 48, 48, (248.0 * a * bar_alpha) as u8),
    );
}

/// Image 9 (Back layer): Roaring animated flames + translucent furious angry Mochi soul
/// erupting upward behind calm innocent Mochi!
fn paint_soul_burn_back(
    painter: &egui::Painter,
    to_body: &impl Fn(f32, f32) -> Pos2,
    to_screen_raw: &impl Fn(f32, f32) -> Pos2,
    sc: f32,
    p: f32,
    t: f32,
) {
    let rise = theme::smootherstep((p / 0.22).min(1.0)) * (1.0 - theme::smootherstep(((p - 0.84) / 0.16).max(0.0)));
    if rise <= 0.02 {
        return;
    }
    let lift_y = (1.0 - rise) * 32.0 + (t * 6.2).sin() * 3.5;
    let flicker = (t * 15.0).sin() * 4.5;

    // 1. Multi-tongue blazing orange-gold flame aura rising behind Mochi
    let outer_flame = vec![
        to_screen_raw(124.0, 214.0),
        to_screen_raw(108.0 + flicker * 0.5, 138.0 + lift_y),
        to_screen_raw(136.0 - flicker * 0.6, 70.0 + lift_y),
        to_screen_raw(166.0 + flicker * 0.7, 26.0 + lift_y),
        to_screen_raw(204.0 - flicker * 0.5, 48.0 + lift_y),
        to_screen_raw(246.0 + flicker * 0.6, 36.0 + lift_y),
        to_screen_raw(274.0 - flicker * 0.5, 92.0 + lift_y),
        to_screen_raw(286.0, 178.0),
        to_screen_raw(238.0, 224.0),
    ];
    paint_center_fan(
        painter,
        to_screen_raw(196.0, 132.0 + lift_y),
        &outer_flame,
        Color32::from_rgba_unmultiplied(255, 120, 44, (195.0 * rise) as u8),
    );
    let inner_flame = vec![
        to_screen_raw(144.0, 206.0),
        to_screen_raw(132.0 - flicker * 0.4, 136.0 + lift_y),
        to_screen_raw(168.0 + flicker * 0.5, 58.0 + lift_y),
        to_screen_raw(206.0 - flicker * 0.5, 72.0 + lift_y),
        to_screen_raw(252.0 + flicker * 0.4, 108.0 + lift_y),
        to_screen_raw(254.0, 198.0),
    ];
    paint_center_fan(
        painter,
        to_screen_raw(194.0, 138.0 + lift_y),
        &inner_flame,
        Color32::from_rgba_unmultiplied(255, 204, 84, (185.0 * rise) as u8),
    );

    // 2. Translucent smoky-grey angry ghost/soul copy of Mochi hovering above its back!
    let soul_fill = Color32::from_rgba_unmultiplied(154, 146, 138, (215.0 * rise) as u8);
    let soul_edge = Color32::from_rgba_unmultiplied(78, 66, 58, (225.0 * rise) as u8);
    let sx = 192.0f32;
    let sy = 112.0 + lift_y;
    let sc_pos = to_body(sx, sy);

    // Raised angry ghost arms on left and right
    let arm_wave = (t * 14.0).sin() * 4.0;
    for (ax, ay, tip_x, tip_y) in [
        (sx - 44.0, sy + 16.0, sx - 76.0, sy - 16.0 + arm_wave),
        (sx + 44.0, sy + 16.0, sx + 74.0, sy - 16.0 - arm_wave),
    ] {
        painter.line_segment([to_body(ax, ay), to_body(tip_x, tip_y)], Stroke::new((20.0 * sc).max(5.2), soul_edge));
        painter.line_segment([to_body(ax, ay), to_body(tip_x, tip_y)], Stroke::new((14.5 * sc).max(3.8), soul_fill));
    }

    // Translucent ghost head + pointed angry ears
    let l_ear = vec![to_body(sx - 46.0, sy - 10.0), to_body(sx - 50.0, sy - 48.0), to_body(sx - 18.0, sy - 28.0)];
    let r_ear = vec![to_body(sx + 46.0, sy - 10.0), to_body(sx + 50.0, sy - 48.0), to_body(sx + 18.0, sy - 28.0)];
    painter.add(egui::Shape::convex_polygon(l_ear.clone(), soul_fill, Stroke::NONE));
    painter.add(egui::Shape::closed_line(l_ear, Stroke::new((2.2 * sc).max(0.85), soul_edge)));
    painter.add(egui::Shape::convex_polygon(r_ear.clone(), soul_fill, Stroke::NONE));
    painter.add(egui::Shape::closed_line(r_ear, Stroke::new((2.2 * sc).max(0.85), soul_edge)));
    paint_ellipse_filled(painter, sc_pos, 52.0 * sc, 42.0 * sc, soul_fill);
    paint_ellipse_stroke(painter, sc_pos, 52.0 * sc, 42.0 * sc, Stroke::new((2.2 * sc).max(0.85), soul_edge));

    // Furious slanted glowing pale-yellow soul eyes (`\ /`) + angry furrowed brows
    let eye_col = Color32::from_rgba_unmultiplied(255, 246, 206, (245.0 * rise) as u8);
    let el = to_body(sx - 20.0, sy - 4.0);
    let er = to_body(sx + 20.0, sy - 4.0);
    paint_ellipse_filled(painter, el, 14.0 * sc, 11.0 * sc, eye_col);
    paint_ellipse_filled(painter, er, 14.0 * sc, 11.0 * sc, eye_col);
    paint_ellipse_stroke(painter, el, 14.0 * sc, 11.0 * sc, Stroke::new((2.0 * sc).max(0.85), soul_edge));
    paint_ellipse_stroke(painter, er, 14.0 * sc, 11.0 * sc, Stroke::new((2.0 * sc).max(0.85), soul_edge));
    painter.line_segment([to_body(sx - 35.0, sy - 18.0), to_body(sx - 6.0, sy - 7.0)], Stroke::new((3.4 * sc).max(1.2), soul_edge));
    painter.line_segment([to_body(sx + 35.0, sy - 18.0), to_body(sx + 6.0, sy - 7.0)], Stroke::new((3.4 * sc).max(1.2), soul_edge));
    painter.circle_filled(to_body(sx, sy + 5.0), (4.2 * sc).max(1.2), soul_edge);
}

/// Image 10 (Back layer): Soft white sleeping mat resting flat beneath Mochi's sick-blanket cocoon.
fn paint_sick_blanket_back(painter: &egui::Painter, to_screen_raw: &impl Fn(f32, f32) -> Pos2, sc: f32, p: f32) {
    let a = prop_alpha(p);
    if a <= 0.02 {
        return;
    }
    let mat_fill = Color32::from_rgba_unmultiplied(250, 250, 252, (238.0 * a) as u8);
    let mat_edge = Color32::from_rgba_unmultiplied(46, 48, 56, (225.0 * a) as u8);
    let mat = vec![
        to_screen_raw(94.0, 246.0),
        to_screen_raw(140.0, 228.0),
        to_screen_raw(292.0, 232.0),
        to_screen_raw(326.0, 252.0),
        to_screen_raw(268.0, 263.0),
        to_screen_raw(144.0, 262.0),
    ];
    painter.add(egui::Shape::convex_polygon(mat.clone(), mat_fill, Stroke::NONE));
    painter.add(egui::Shape::closed_line(mat, Stroke::new((2.0 * sc).max(0.9), mat_edge)));
}

/// Image 10 (Front layer): Cozy puffy white blanket draped snugly over Mochi's head & back,
/// framing its pitiful wide eyes + tiny paws gripping a plush white pillow while shivering!
fn paint_sick_blanket_front(
    painter: &egui::Painter,
    to_body: &impl Fn(f32, f32) -> Pos2,
    to_screen_raw: &impl Fn(f32, f32) -> Pos2,
    sc: f32,
    p: f32,
    t: f32,
) {
    let a = prop_alpha(p);
    if a <= 0.02 {
        return;
    }
    let shiver = (t * 30.0).sin() * 2.0;
    let white = Color32::from_rgba_unmultiplied(252, 252, 255, (248.0 * a) as u8);
    let shade = Color32::from_rgba_unmultiplied(226, 229, 238, (235.0 * a) as u8);
    let ink = Color32::from_rgba_unmultiplied(32, 34, 42, (242.0 * a) as u8);

    // 1. Puffy draped white blanket hood (drawn as top dome + left drape + right drape so Mochi's eyes peek cleanly!)
    let top_hood = vec![
        to_body(104.0 + shiver, 168.0),
        to_body(134.0 + shiver, 102.0),
        to_body(210.0 + shiver, 92.0),
        to_body(286.0 + shiver, 104.0),
        to_body(314.0 + shiver, 168.0),
        to_body(278.0 + shiver, 146.0),
        to_body(210.0 + shiver, 134.0),
        to_body(142.0 + shiver, 146.0),
    ];
    paint_center_fan(painter, to_body(210.0 + shiver, 118.0), &top_hood, white);
    painter.add(egui::Shape::closed_line(top_hood, Stroke::new((2.2 * sc).max(0.95), ink)));

    // Left cozy blanket drape
    let left_drape = vec![
        to_body(104.0 + shiver, 166.0),
        to_body(144.0 + shiver, 146.0),
        to_body(146.0 + shiver, 212.0),
        to_screen_raw(166.0 + shiver * 0.5, 252.0),
        to_screen_raw(104.0 + shiver * 0.5, 246.0),
    ];
    painter.add(egui::Shape::convex_polygon(left_drape.clone(), white, Stroke::NONE));
    painter.add(egui::Shape::closed_line(left_drape, Stroke::new((2.0 * sc).max(0.9), ink)));

    // Right cozy blanket drape
    let right_drape = vec![
        to_body(276.0 + shiver, 146.0),
        to_body(314.0 + shiver, 166.0),
        to_screen_raw(314.0 + shiver * 0.5, 246.0),
        to_screen_raw(264.0 + shiver * 0.5, 250.0),
        to_body(272.0 + shiver, 206.0),
    ];
    painter.add(egui::Shape::convex_polygon(right_drape.clone(), shade, Stroke::NONE));
    painter.add(egui::Shape::closed_line(right_drape, Stroke::new((2.0 * sc).max(0.9), ink)));

    // 2. Plump front white pillow tucked right beneath Mochi's chin
    let pillow = vec![
        to_screen_raw(144.0, 214.0),
        to_screen_raw(276.0, 212.0),
        to_screen_raw(306.0, 244.0),
        to_screen_raw(248.0, 258.0),
        to_screen_raw(158.0, 256.0),
    ];
    painter.add(egui::Shape::convex_polygon(pillow.clone(), white, Stroke::NONE));
    painter.add(egui::Shape::closed_line(pillow, Stroke::new((2.2 * sc).max(0.95), ink)));

    // 3. Cute tiny dark paws gripping the top edge of the front pillow (just like Image 10!)
    paint_paw(painter, to_body(164.0 + shiver, 212.0), sc * 0.72, 0.85, hex(0xF4ECFF), hex(0xFFD046), a);
    paint_paw(painter, to_body(258.0 + shiver, 208.0), sc * 0.72, 0.85, hex(0xF4ECFF), hex(0xFFD046), a);

    // 4. Dotted comic shiver arcs pulsing along the upper blanket ridges
    let dot_a = (0.45 + 0.55 * (t * 18.0).sin().abs()) * a;
    let dot_col = Color32::from_rgba_unmultiplied(235, 240, 255, (215.0 * dot_a) as u8);
    for &(dx, dy) in &[
        (114.0f32, 124.0f32),
        (106.0, 136.0),
        (100.0, 148.0),
        (296.0, 122.0),
        (304.0, 134.0),
        (310.0, 146.0),
    ] {
        painter.circle_filled(to_body(dx + shiver, dy), (2.5 * sc).max(0.9), dot_col);
    }
}

/// Image 11 (Back layer): Rear white bathtub lip & fluffy back soap foam bubbles.
fn paint_bubble_bath_back(painter: &egui::Painter, to_screen_raw: &impl Fn(f32, f32) -> Pos2, sc: f32, p: f32, t: f32) {
    let a = prop_alpha(p);
    if a <= 0.02 {
        return;
    }
    let foam = Color32::from_rgba_unmultiplied(250, 252, 255, (232.0 * a) as u8);
    let ink = Color32::from_rgba_unmultiplied(36, 38, 46, (215.0 * a) as u8);
    let bob = (t * 2.5).sin() * 2.0;

    // Fluffy soap foam mound peeking behind Mochi on the left side of the tub
    for &(fx, fy, fr) in &[(136.0f32, 198.0f32, 16.0f32), (156.0, 190.0, 19.0), (178.0, 196.0, 15.0)] {
        let c = to_screen_raw(fx, fy + bob);
        painter.circle_filled(c, fr * sc, foam);
        painter.circle_stroke(c, fr * sc, Stroke::new((1.6 * sc).max(0.75), ink));
    }
}

/// Image 11 (Front layer): White rolled bath towel turban over Mochi's head, white clawfoot bathtub,
/// fluffy soap foam, floating iridescent soap bubbles & cute yellow rubber ducky!
fn paint_bubble_bath_front(
    painter: &egui::Painter,
    to_head: &impl Fn(f32, f32) -> Pos2,
    to_screen_raw: &impl Fn(f32, f32) -> Pos2,
    sc: f32,
    p: f32,
    t: f32,
) {
    let a = prop_alpha(p);
    if a <= 0.02 {
        return;
    }
    let white = Color32::from_rgba_unmultiplied(252, 253, 255, (248.0 * a) as u8);
    let tub_shade = Color32::from_rgba_unmultiplied(232, 236, 245, (240.0 * a) as u8);
    let ink = Color32::from_rgba_unmultiplied(30, 32, 40, (245.0 * a) as u8);

    // 1. Cozy white spa bath towel turban wrapped snugly over Mochi's crown & ears (leaving eyes crystal clear!)
    let turban_top = vec![
        to_head(124.0, 146.0),
        to_head(134.0, 100.0),
        to_head(186.0, 74.0),
        to_head(264.0, 78.0),
        to_head(300.0, 114.0),
        to_head(310.0, 174.0),
        to_head(286.0, 178.0),
        to_head(278.0, 134.0),
        to_head(216.0, 118.0),
        to_head(154.0, 132.0),
    ];
    paint_center_fan(painter, to_head(220.0, 104.0), &turban_top, white);
    painter.add(egui::Shape::closed_line(turban_top, Stroke::new((2.2 * sc).max(0.95), ink)));
    // Soft inner towel fold line
    painter.line_segment([to_head(144.0, 116.0), to_head(278.0, 120.0)], Stroke::new((1.6 * sc).max(0.75), ink));
    // Cute little pom-pom towel corner on right
    let pom = to_head(308.0, 176.0);
    painter.circle_filled(pom, (8.0 * sc).max(2.2), white);
    painter.circle_stroke(pom, (8.0 * sc).max(2.2), Stroke::new((1.8 * sc).max(0.8), ink));

    // 2. Classic white clawfoot bathtub in front (`y = 200..258`)
    let foot_col = Color32::from_rgba_unmultiplied(198, 174, 142, (245.0 * a) as u8);
    for fx in [140.0f32, 276.0] {
        let foot = vec![
            to_screen_raw(fx - 9.0, 248.0),
            to_screen_raw(fx + 9.0, 248.0),
            to_screen_raw(fx + 5.0, 261.0),
            to_screen_raw(fx - 5.0, 261.0),
        ];
        painter.add(egui::Shape::convex_polygon(foot.clone(), foot_col, Stroke::NONE));
        painter.add(egui::Shape::closed_line(foot, Stroke::new((1.8 * sc).max(0.8), ink)));
    }
    let tub = vec![
        to_screen_raw(104.0, 200.0),
        to_screen_raw(316.0, 200.0),
        to_screen_raw(296.0, 250.0),
        to_screen_raw(124.0, 250.0),
    ];
    painter.add(egui::Shape::convex_polygon(tub.clone(), white, Stroke::NONE));
    painter.add(egui::Shape::closed_line(tub, Stroke::new((2.4 * sc).max(1.0), ink)));
    // Flared rounded top rim of the bathtub
    let rim_r = Rect::from_min_max(to_screen_raw(94.0, 194.0), to_screen_raw(326.0, 207.0));
    painter.rect_filled(rim_r, (6.0 * sc).max(2.2), tub_shade);
    painter.rect_stroke(rim_r, (6.0 * sc).max(2.2), Stroke::new((2.2 * sc).max(0.95), ink), StrokeKind::Middle);

    // Cute little black paw resting on the rim of the tub
    paint_paw(painter, to_screen_raw(184.0, 197.0), sc * 0.78, 0.85, Color32::WHITE, hex(0xF4ECFF), a);

    // 3. Cute yellow rubber ducky sitting happily beside the tub (bottom-left, matching Image 11!)
    let duck_yellow = Color32::from_rgba_unmultiplied(255, 216, 74, (250.0 * a) as u8);
    let duck_beak = Color32::from_rgba_unmultiplied(245, 134, 62, (250.0 * a) as u8);
    let dc = to_screen_raw(156.0, 248.0);
    paint_ellipse_filled(painter, dc, 18.0 * sc, 12.5 * sc, duck_yellow);
    paint_ellipse_stroke(painter, dc, 18.0 * sc, 12.5 * sc, Stroke::new((1.8 * sc).max(0.8), ink));
    let dh = to_screen_raw(148.0, 234.0);
    painter.circle_filled(dh, 11.0 * sc, duck_yellow);
    painter.circle_stroke(dh, 11.0 * sc, Stroke::new((1.8 * sc).max(0.8), ink));
    // Orange duck beak + tiny dark eye
    let beak = vec![
        to_screen_raw(139.0, 232.0),
        to_screen_raw(127.0, 236.0),
        to_screen_raw(139.0, 240.0),
    ];
    painter.add(egui::Shape::convex_polygon(beak.clone(), duck_beak, Stroke::NONE));
    painter.add(egui::Shape::closed_line(beak, Stroke::new((1.4 * sc).max(0.7), ink)));
    painter.circle_filled(to_screen_raw(145.0, 231.0), (2.2 * sc).max(0.85), ink);

    // 4. Floating animated iridescent soap bubbles rising around the bathtub
    for (idx, &(bx, by, br)) in [(126.0f32, 162.0f32, 8.5f32), (144.0, 144.0, 5.5), (318.0, 148.0, 7.5), (332.0, 168.0, 10.0)].iter().enumerate() {
        let ph = (t * 0.75 + idx as f32 * 0.27).fract();
        let pos = to_screen_raw(bx + (t * 2.4 + idx as f32).sin() * 4.0, by - ph * 26.0);
        let ba = (1.0 - ph) * a;
        painter.circle_filled(pos, br * sc, Color32::from_rgba_unmultiplied(210, 240, 255, (72.0 * ba) as u8));
        painter.circle_stroke(pos, br * sc, Stroke::new((1.6 * sc).max(0.75), Color32::from_rgba_unmultiplied(240, 248, 255, (220.0 * ba) as u8)));
        painter.circle_filled(pos + vec2(-br * sc * 0.3, -br * sc * 0.3), (br * sc * 0.28).max(0.7), Color32::from_rgba_unmultiplied(255, 255, 255, (220.0 * ba) as u8));
    }
}

/// Image 12 (Back layer): White porcelain toilet tank & raised tall curved toilet lid behind Mochi.
fn paint_toilet_time_back(painter: &egui::Painter, to_screen_raw: &impl Fn(f32, f32) -> Pos2, sc: f32, p: f32) {
    let a = prop_alpha(p);
    if a <= 0.02 {
        return;
    }
    let porcelain = Color32::from_rgba_unmultiplied(250, 250, 252, (246.0 * a) as u8);
    let ink = Color32::from_rgba_unmultiplied(28, 30, 38, (242.0 * a) as u8);

    // Porcelain toilet tank on the left
    let tank = Rect::from_min_max(to_screen_raw(98.0, 166.0), to_screen_raw(144.0, 244.0));
    painter.rect_filled(tank, (6.0 * sc).max(2.0), porcelain);
    painter.rect_stroke(tank, (6.0 * sc).max(2.0), Stroke::new((2.2 * sc).max(0.95), ink), StrokeKind::Middle);
    // Tank top lid
    let lid_cap = Rect::from_min_max(to_screen_raw(94.0, 158.0), to_screen_raw(148.0, 169.0));
    painter.rect_filled(lid_cap, (4.0 * sc).max(1.5), porcelain);
    painter.rect_stroke(lid_cap, (4.0 * sc).max(1.5), Stroke::new((2.0 * sc).max(0.9), ink), StrokeKind::Middle);

    // Tall curved raised toilet seat lid behind Mochi's back
    paint_ellipse_filled(painter, to_screen_raw(154.0, 180.0), 22.0 * sc, 54.0 * sc, porcelain);
    paint_ellipse_stroke(painter, to_screen_raw(154.0, 180.0), 22.0 * sc, 54.0 * sc, Stroke::new((2.2 * sc).max(0.95), ink));
}

/// Image 12 (Front layer): Porcelain toilet bowl, terracotta footstool, glowing smartphone in Mochi's paws,
/// right wall toilet paper roll, and the iconic orange-and-yellow smiley sticker badge!
fn paint_toilet_time_front(
    painter: &egui::Painter,
    to_body: &impl Fn(f32, f32) -> Pos2,
    to_screen_raw: &impl Fn(f32, f32) -> Pos2,
    sc: f32,
    p: f32,
    t: f32,
) {
    let a = prop_alpha(p);
    if a <= 0.02 {
        return;
    }
    let porcelain = Color32::from_rgba_unmultiplied(252, 252, 255, (248.0 * a) as u8);
    let ink = Color32::from_rgba_unmultiplied(28, 30, 38, (245.0 * a) as u8);
    let stool_col = Color32::from_rgba_unmultiplied(206, 126, 88, (250.0 * a) as u8);
    let stool_top = Color32::from_rgba_unmultiplied(228, 152, 110, (250.0 * a) as u8);

    // 1. White porcelain toilet bowl base beneath Mochi
    let bowl = vec![
        to_screen_raw(124.0, 214.0),
        to_screen_raw(248.0, 216.0),
        to_screen_raw(234.0, 256.0),
        to_screen_raw(134.0, 256.0),
    ];
    painter.add(egui::Shape::convex_polygon(bowl.clone(), porcelain, Stroke::NONE));
    painter.add(egui::Shape::closed_line(bowl, Stroke::new((2.2 * sc).max(0.95), ink)));

    // 2. Cute terracotta-brown footstool at bottom-right (matching Image 12!)
    let stool_body = vec![
        to_screen_raw(210.0, 240.0),
        to_screen_raw(264.0, 240.0),
        to_screen_raw(270.0, 261.0),
        to_screen_raw(204.0, 261.0),
    ];
    painter.add(egui::Shape::convex_polygon(stool_body.clone(), stool_col, Stroke::NONE));
    painter.add(egui::Shape::closed_line(stool_body, Stroke::new((2.0 * sc).max(0.9), ink)));
    let stool_deck = Rect::from_min_max(to_screen_raw(208.0, 234.0), to_screen_raw(266.0, 243.0));
    painter.rect_filled(stool_deck, (3.0 * sc).max(1.2), stool_top);
    painter.rect_stroke(stool_deck, (3.0 * sc).max(1.2), Stroke::new((1.8 * sc).max(0.85), ink), StrokeKind::Middle);

    // 3. Cute smartphone held in Mochi's paws while scrolling casually!
    let scroll_bob = (t * 6.0).sin() * 1.8;
    let phone = vec![
        to_body(236.0, 190.0 + scroll_bob),
        to_body(266.0, 184.0 + scroll_bob),
        to_body(254.0, 216.0 + scroll_bob),
        to_body(224.0, 220.0 + scroll_bob),
    ];
    painter.add(egui::Shape::convex_polygon(phone.clone(), stool_col, Stroke::NONE));
    painter.add(egui::Shape::closed_line(phone, Stroke::new((2.0 * sc).max(0.9), ink)));
    // Soft glowing phone screen reflection toward Mochi's face
    painter.circle_filled(
        to_body(232.0, 196.0 + scroll_bob),
        (10.0 * sc).max(2.6),
        Color32::from_rgba_unmultiplied(180, 226, 255, (72.0 * a) as u8),
    );
    paint_paw(painter, to_body(226.0, 206.0 + scroll_bob), sc * 0.76, 0.90, hex(0xF4ECFF), hex(0xFFD046), a);

    // 4. Wall-mounted white toilet paper roll hanging to the right
    let holder = Rect::from_min_max(to_screen_raw(306.0, 182.0), to_screen_raw(322.0, 204.0));
    painter.rect_filled(holder, 1.5, Color32::from_rgba_unmultiplied(166, 168, 178, (240.0 * a) as u8));
    painter.rect_stroke(holder, 1.5, Stroke::new((1.6 * sc).max(0.75), ink), StrokeKind::Middle);
    let tp_sheet = vec![
        to_screen_raw(288.0, 190.0),
        to_screen_raw(312.0, 194.0),
        to_screen_raw(308.0, 232.0),
        to_screen_raw(284.0, 226.0),
    ];
    painter.add(egui::Shape::convex_polygon(tp_sheet.clone(), porcelain, Stroke::NONE));
    painter.add(egui::Shape::closed_line(tp_sheet, Stroke::new((1.8 * sc).max(0.8), ink)));
    let roll_c = to_screen_raw(306.0, 196.0);
    paint_ellipse_filled(painter, roll_c, 9.0 * sc, 11.5 * sc, porcelain);
    paint_ellipse_stroke(painter, roll_c, 9.0 * sc, 11.5 * sc, Stroke::new((1.8 * sc).max(0.8), ink));
    painter.circle_filled(roll_c, (3.2 * sc).max(1.0), Color32::from_rgba_unmultiplied(150, 152, 162, (235.0 * a) as u8));

    // 5. Iconic round orange-and-yellow smiley sticker badge (`HAVE A GOOD TIME!`) on the toilet bowl!
    let bc = to_screen_raw(176.0, 230.0);
    let br = (21.0 * sc).max(5.2);
    painter.circle_filled(bc, br, Color32::from_rgba_unmultiplied(234, 108, 48, (250.0 * a) as u8));
    painter.circle_stroke(bc, br, Stroke::new((1.6 * sc).max(0.75), ink));
    painter.circle_filled(bc, br * 0.62, Color32::from_rgba_unmultiplied(255, 214, 72, (250.0 * a) as u8));
    painter.circle_stroke(bc, br * 0.62, Stroke::new((1.2 * sc).max(0.65), ink));
    // Cute smiley face inside the yellow circle
    painter.circle_filled(bc + vec2(-br * 0.22, -br * 0.14), (br * 0.10).max(0.8), ink);
    painter.circle_filled(bc + vec2(br * 0.22, -br * 0.14), (br * 0.10).max(0.8), ink);
    let smile = vec![
        bc + vec2(-br * 0.28, br * 0.08),
        bc + vec2(0.0, br * 0.28),
        bc + vec2(br * 0.28, br * 0.08),
    ];
    painter.add(egui::Shape::line(smile, Stroke::new((1.4 * sc).max(0.7), ink)));
}

/// Image 13 (Back layer): Clear glass fishbowl interior tint & back rim oval behind Mochi.
fn paint_fishbowl_back(painter: &egui::Painter, to_screen_raw: &impl Fn(f32, f32) -> Pos2, sc: f32, p: f32) {
    let a = prop_alpha(p);
    if a <= 0.02 {
        return;
    }
    let glass_tint = Color32::from_rgba_unmultiplied(198, 236, 255, (56.0 * a) as u8);
    let glass_edge = Color32::from_rgba_unmultiplied(230, 246, 255, (195.0 * a) as u8);

    // Rounded glass bowl back interior
    let bc = to_screen_raw(210.0, 200.0);
    paint_ellipse_filled(painter, bc, 104.0 * sc, 64.0 * sc, glass_tint);
    // Back half of the top elliptical glass rim
    paint_ellipse_stroke(painter, to_screen_raw(210.0, 134.0), 86.0 * sc, 11.5 * sc, Stroke::new((2.2 * sc).max(0.95), glass_edge));
}

/// Image 13 (Front layer): Liquid-cat Mochi pressed against clear curved glass fishbowl wall
/// with adorable toe-bean paws pressed flat on the glass & crisp white glass specular reflections!
fn paint_fishbowl_front(
    painter: &egui::Painter,
    to_body: &impl Fn(f32, f32) -> Pos2,
    to_screen_raw: &impl Fn(f32, f32) -> Pos2,
    sc: f32,
    p: f32,
    t: f32,
) {
    let a = prop_alpha(p);
    if a <= 0.02 {
        return;
    }
    let glass_rim = Color32::from_rgba_unmultiplied(240, 250, 255, (238.0 * a) as u8);
    let glass_ink = Color32::from_rgba_unmultiplied(24, 30, 44, (220.0 * a) as u8);
    let bean_col = Color32::from_rgba_unmultiplied(255, 246, 250, (245.0 * a) as u8);
    let wiggle = (t * 3.2).sin() * 2.0;

    // 1. Two adorable cat paws pressed flat against the inside of the glass showing crisp toe beans!
    for &(px, py, rot_deg) in &[(166.0f32, 152.0f32 + wiggle, -32.0f32), (162.0, 224.0 - wiggle * 0.5, 10.0)] {
        let center = to_body(px, py);
        // Main rounded metacarpal pad
        paint_ellipse_filled(painter, center, (9.2 * sc).max(2.4), (7.2 * sc).max(2.0), bean_col);
        // 3 tiny round toe beans pressed above the pad
        for &(tx, ty) in &[(-9.5f32, -8.5f32), (0.0, -11.5), (9.5, -8.5)] {
            let r = rotate_around([px + tx, py + ty], [px, py], rot_deg);
            painter.circle_filled(to_body(r[0], r[1]), (3.4 * sc).max(1.0), bean_col);
        }
    }

    // 2. Curved glossy glass fishbowl front contour (flat base + bulbous curved sides)
    let mut bowl = vec![[124.0, 134.0]];
    cubic([124.0, 134.0], [92.0, 178.0], [102.0, 242.0], [146.0, 258.0], 12, &mut bowl);
    quad([146.0, 258.0], [210.0, 263.0], [274.0, 258.0], 8, &mut bowl);
    cubic([274.0, 258.0], [318.0, 242.0], [328.0, 178.0], [296.0, 134.0], 12, &mut bowl);
    let bowl_scr: Vec<Pos2> = bowl.iter().map(|&[x, y]| to_screen_raw(x, y)).collect();
    painter.add(egui::Shape::line(bowl_scr.clone(), Stroke::new((6.0 * sc).max(2.0), glass_ink)));
    painter.add(egui::Shape::line(bowl_scr, Stroke::new((3.0 * sc).max(1.1), glass_rim)));

    // Front glass lip rim across the top opening
    let mut lip = vec![[124.0, 134.0]];
    quad([124.0, 134.0], [210.0, 148.0], [296.0, 134.0], 12, &mut lip);
    let lip_scr: Vec<Pos2> = lip.iter().map(|&[x, y]| to_screen_raw(x, y)).collect();
    painter.add(egui::Shape::line(lip_scr.clone(), Stroke::new((4.8 * sc).max(1.6), glass_ink)));
    painter.add(egui::Shape::line(lip_scr, Stroke::new((2.4 * sc).max(0.95), glass_rim)));

    // 3. Crisp curved white specular glass reflections along left and right curved walls
    let mut shine_l = vec![[122.0, 152.0]];
    quad([122.0, 152.0], [108.0, 194.0], [128.0, 232.0], 8, &mut shine_l);
    painter.add(egui::Shape::line(
        shine_l.iter().map(|&[x, y]| to_screen_raw(x, y)).collect(),
        Stroke::new((3.4 * sc).max(1.1), Color32::from_rgba_unmultiplied(255, 255, 255, (178.0 * a) as u8)),
    ));
    let mut shine_r = vec![[298.0, 156.0]];
    quad([298.0, 156.0], [312.0, 194.0], [292.0, 234.0], 8, &mut shine_r);
    painter.add(egui::Shape::line(
        shine_r.iter().map(|&[x, y]| to_screen_raw(x, y)).collect(),
        Stroke::new((3.0 * sc).max(1.0), Color32::from_rgba_unmultiplied(255, 255, 255, (158.0 * a) as u8)),
    ));
}

/// Image 1: Upgraded DJ Turntable Deck — angled white rounded plinth with 3D bevel, spinning glossy black vinyl
/// with a rotating white cat paw-print (`🐾`) center label, tonearm, cue buttons, pitch fader & floating notes!
fn paint_dj_turntable(
    painter: &egui::Painter,
    to_screen_raw: &impl Fn(f32, f32) -> Pos2,
    sc: f32,
    bp: f32,
    t: f32,
    a: f32,
) {
    if a <= 0.02 {
        return;
    }
    let white = Color32::from_rgba_unmultiplied(252, 252, 255, (248.0 * a) as u8);
    let bevel = Color32::from_rgba_unmultiplied(218, 222, 234, (245.0 * a) as u8);
    let ink = Color32::from_rgba_unmultiplied(16, 18, 28, (250.0 * a) as u8);
    let vinyl_groove = Color32::from_rgba_unmultiplied(96, 110, 148, (145.0 * a) as u8);

    // 1. 3D bottom lip bevel of the DJ deck plinth
    let base_lip = vec![
        to_screen_raw(104.0, 248.0),
        to_screen_raw(288.0, 248.0),
        to_screen_raw(314.0, 222.0),
        to_screen_raw(314.0, 230.0),
        to_screen_raw(288.0, 260.0),
        to_screen_raw(104.0, 260.0),
    ];
    painter.add(egui::Shape::convex_polygon(base_lip.clone(), bevel, Stroke::NONE));
    painter.add(egui::Shape::closed_line(base_lip, Stroke::new((2.2 * sc).max(0.95), ink)));

    // 2. Angled white turntable top surface (isometric parallelogram matching Image 1!)
    let top_deck = vec![
        to_screen_raw(130.0, 206.0),
        to_screen_raw(312.0, 208.0),
        to_screen_raw(286.0, 254.0),
        to_screen_raw(102.0, 252.0),
    ];
    painter.add(egui::Shape::convex_polygon(top_deck.clone(), white, Stroke::NONE));
    painter.add(egui::Shape::closed_line(top_deck, Stroke::new((2.6 * sc).max(1.05), ink)));

    // 3. Glossy black spinning vinyl platter on the left-center with spinning white cat paw-print label!
    let vc = to_screen_raw(186.0, 228.0);
    let vrx = 52.0 * sc;
    let vry = 21.5 * sc;
    paint_ellipse_filled(painter, vc + vec2(0.0, 2.5 * sc), vrx * 1.03, vry * 1.04, bevel);
    paint_ellipse_stroke(painter, vc + vec2(0.0, 2.5 * sc), vrx * 1.03, vry * 1.04, Stroke::new((1.8 * sc).max(0.8), ink));
    paint_ellipse_filled(painter, vc, vrx, vry, ink);
    paint_ellipse_stroke(painter, vc, vrx * 0.74, vry * 0.74, Stroke::new(0.85, vinyl_groove));

    // Rotating white cat paw-print (`🐾`) in center of vinyl (spins & scratches with beat_phase!)
    let spin_deg = (bp * 180.0 + (bp * TAU).sin() * 28.0) % 360.0;
    let paw_pt = |dx: f32, dy: f32| -> Pos2 {
        let rad = spin_deg.to_radians();
        let rx = dx * rad.cos() - dy * rad.sin();
        let ry = (dx * rad.sin() + dy * rad.cos()) * 0.48;
        vc + vec2(rx * sc, ry * sc)
    };
    paint_ellipse_filled(painter, paw_pt(0.0, 3.0), (8.5 * sc).max(2.1), (4.6 * sc).max(1.3), white);
    for &(tx, ty) in &[(-9.5f32, -6.5f32), (-3.2, -10.0), (3.5, -10.0), (9.5, -6.0)] {
        painter.circle_filled(paw_pt(tx, ty), (2.7 * sc).max(0.85), white);
    }

    // 4. Cue/Start round buttons on bottom-left corner of the turntable
    for &(bx, by, filled) in &[(126.0f32, 238.0f32, true), (118.0, 246.0, false), (132.0, 247.0, false)] {
        let p = to_screen_raw(bx, by);
        let r = (4.2 * sc).max(1.2);
        if filled {
            painter.circle_filled(p, r, ink);
        } else {
            painter.circle_filled(p, r, white);
            painter.circle_stroke(p, r, Stroke::new((1.8 * sc).max(0.75), ink));
        }
    }

    // 5. Pivoting tonearm + pitch fader slider on the right side of the deck
    let pivot = to_screen_raw(266.0, 218.0);
    painter.circle_filled(pivot, (7.0 * sc).max(2.0), white);
    painter.circle_stroke(pivot, (7.0 * sc).max(2.0), Stroke::new((2.2 * sc).max(0.9), ink));
    let stylus_sway = (bp * TAU).sin() * 2.5;
    let stylus = to_screen_raw(246.0 + stylus_sway, 244.0);
    painter.line_segment([pivot, stylus], Stroke::new((3.8 * sc).max(1.2), ink));
    painter.line_segment([pivot, stylus], Stroke::new((1.6 * sc).max(0.65), white));
    painter.circle_filled(stylus, (4.2 * sc).max(1.2), ink);

    // Pitch slider slot & moving fader knob
    let f0 = to_screen_raw(284.0, 224.0);
    let f1 = to_screen_raw(272.0, 247.0);
    painter.line_segment([f0, f1], Stroke::new((2.8 * sc).max(1.0), ink));
    let fu = 0.5 + 0.35 * (t * 2.6).sin();
    let fknob = f0.lerp(f1, fu);
    painter.circle_filled(fknob, (3.6 * sc).max(1.1), hex(0xF396D8));

    // 6. Floating bobbing DJ music notes (`♪ ♫`) on the left above the turntable (matching Image 1!)
    let n_bob = (t * 4.4).sin() * 4.0;
    painter.text(
        to_screen_raw(104.0, 174.0 + n_bob),
        egui::Align2::CENTER_CENTER,
        "♫",
        theme::bold((18.0 * sc).max(8.5)),
        Color32::from_rgba_unmultiplied(245, 242, 255, (235.0 * a) as u8),
    );
    painter.text(
        to_screen_raw(122.0, 186.0 - n_bob * 0.7),
        egui::Align2::CENTER_CENTER,
        "♪",
        theme::bold((15.0 * sc).max(7.5)),
        Color32::from_rgba_unmultiplied(243, 150, 216, (230.0 * a) as u8),
    );
}

/// Image 2: Rockstar Electric Guitar — sleek high-contrast black & white Strat-style electric guitar
/// held diagonally across Mochi's chest with rapid strumming paws & edgy rock-shard sparks!
fn paint_play_guitar(
    painter: &egui::Painter,
    to_body: &impl Fn(f32, f32) -> Pos2,
    sc: f32,
    p: f32,
    bp: f32,
    t: f32,
) {
    let a = prop_alpha(p);
    if a <= 0.02 {
        return;
    }
    let ink = Color32::from_rgba_unmultiplied(10, 12, 20, (252.0 * a) as u8);
    let white = Color32::from_rgba_unmultiplied(250, 250, 255, (250.0 * a) as u8);
    let silver = Color32::from_rgba_unmultiplied(186, 194, 212, (235.0 * a) as u8);
    let rock_tilt = (bp * TAU).sin() * 4.2;
    let pivot = [196.0f32, 216.0f32];
    let pt = |x: f32, y: f32| -> Pos2 {
        let r = rotate_around([x, y], pivot, rock_tilt);
        to_body(r[0], r[1])
    };

    // 1. Sleek Strat-style electric guitar body at lower-left (`(124..224, 192..262)`)
    let body_outer = vec![
        pt(130.0, 224.0),
        pt(152.0, 200.0),
        pt(184.0, 194.0),
        pt(204.0, 186.0), // upper cutaway horn
        pt(214.0, 204.0),
        pt(226.0, 226.0), // lower cutaway horn
        pt(194.0, 254.0),
        pt(152.0, 260.0),
        pt(126.0, 246.0),
    ];
    paint_center_fan(painter, pt(174.0, 226.0), &body_outer, ink);
    painter.add(egui::Shape::closed_line(body_outer, Stroke::new((2.6 * sc).max(1.0), white)));

    // Crisp bright white contoured pickguard over the dark guitar body (matching Image 2!)
    let pickguard = vec![
        pt(154.0, 220.0),
        pt(192.0, 202.0),
        pt(218.0, 222.0),
        pt(192.0, 248.0),
        pt(156.0, 252.0),
    ];
    painter.add(egui::Shape::convex_polygon(pickguard.clone(), white, Stroke::NONE));
    // Bridge pickup rectangle + 3 tiny tone knobs
    let bridge = vec![pt(146.0, 232.0), pt(164.0, 222.0), pt(174.0, 238.0), pt(156.0, 248.0)];
    painter.add(egui::Shape::convex_polygon(bridge, ink, Stroke::NONE));
    for &(kx, ky) in &[(166.0f32, 246.0f32), (176.0, 241.0), (186.0, 236.0)] {
        painter.circle_filled(pt(kx, ky), (2.8 * sc).max(0.9), ink);
    }

    // 2. Crisp white guitar neck angling up-right to classic black headstock with 6 white tuning pegs!
    let neck = vec![
        pt(204.0, 204.0),
        pt(296.0, 152.0),
        pt(304.0, 166.0),
        pt(214.0, 220.0),
    ];
    painter.add(egui::Shape::convex_polygon(neck.clone(), white, Stroke::NONE));
    painter.add(egui::Shape::closed_line(neck, Stroke::new((2.0 * sc).max(0.85), ink)));
    // Subtle guitar strings shimmering across neck & pickguard
    for s in 0..3 {
        let off = (s as f32 - 1.0) * 3.5;
        painter.line_segment(
            [pt(156.0, 234.0 + off), pt(298.0, 158.0 + off * 0.7)],
            Stroke::new(0.65, silver),
        );
    }
    // Black angled headstock + 6 crisp white tuning pegs
    let head = vec![
        pt(292.0, 148.0),
        pt(326.0, 134.0),
        pt(334.0, 148.0),
        pt(302.0, 168.0),
    ];
    painter.add(egui::Shape::convex_polygon(head.clone(), ink, Stroke::NONE));
    painter.add(egui::Shape::closed_line(head, Stroke::new((1.8 * sc).max(0.8), white)));
    for k in 0..5 {
        let u = k as f32 / 4.0;
        painter.circle_filled(pt(296.0 + u * 26.0, 142.0 - u * 11.0), (2.2 * sc).max(0.8), white);
    }

    // 3. Strumming left paw + fretting right paw animating rapidly with the riff!
    let strum_y = (t * 18.0).sin() * 7.0;
    let fret_u = 0.5 + 0.45 * (t * 5.2).sin();
    paint_paw(painter, pt(178.0, 214.0 + strum_y), sc * 0.84, 0.92, white, hex(0xF4ECFF), a);
    paint_paw(painter, pt(246.0 + fret_u * 26.0, 190.0 - fret_u * 15.0), sc * 0.80, 0.92, white, hex(0xF4ECFF), a);

    // 4. Edgy flying rock triangles/shards pulsing around Mochi (matching Image 2!)
    let pulse = 0.55 + 0.45 * (bp * TAU * 2.0).sin().abs();
    let shard_col = Color32::from_rgba_unmultiplied(255, 255, 255, (215.0 * a * pulse) as u8);
    let accent_col = Color32::from_rgba_unmultiplied(255, 208, 70, (220.0 * a * pulse) as u8);
    for (idx, &(sx, sy, sz, col)) in [
        (114.0f32, 184.0f32, 11.0f32, shard_col),
        (132.0, 146.0, 8.0, accent_col),
        (296.0, 198.0, 13.0, shard_col),
        (312.0, 120.0, 8.5, accent_col),
    ]
    .iter()
    .enumerate()
    {
        let drift = (t * 6.0 + idx as f32 * 1.4).sin() * 3.0;
        let tri = vec![
            to_body(sx + drift, sy - sz),
            to_body(sx + sz * 0.9 + drift, sy + sz * 0.6),
            to_body(sx - sz * 0.7 + drift, sy + sz * 0.4),
        ];
        painter.add(egui::Shape::convex_polygon(tri, col, Stroke::NONE));
    }
}

/// Image 3: Bongo Cat Red Mini Piano/Synthesizer Keyboard — isometric red chassis with white knobs,
/// crisp perspective white & black keys that illuminate as Mochi's alternating paws tap-tap on beat!
fn paint_play_piano(
    painter: &egui::Painter,
    to_body: &impl Fn(f32, f32) -> Pos2,
    to_screen_raw: &impl Fn(f32, f32) -> Pos2,
    sc: f32,
    p: f32,
    bp: f32,
    t: f32,
) {
    let a = prop_alpha(p);
    if a <= 0.02 {
        return;
    }
    let ink = Color32::from_rgba_unmultiplied(18, 18, 24, (250.0 * a) as u8);
    let red_top = Color32::from_rgba_unmultiplied(212, 46, 46, (250.0 * a) as u8);
    let red_front = Color32::from_rgba_unmultiplied(166, 26, 28, (250.0 * a) as u8);
    let white_key = Color32::from_rgba_unmultiplied(250, 250, 254, (250.0 * a) as u8);
    let pressed_key = Color32::from_rgba_unmultiplied(255, 214, 118, (252.0 * a) as u8);
    let black_key = Color32::from_rgba_unmultiplied(54, 56, 66, (250.0 * a) as u8);
    let white_knob = Color32::from_rgba_unmultiplied(252, 252, 255, (250.0 * a) as u8);

    // Isometric keyboard coordinates (tilted slightly like Image 3!)
    let tl = [142.0f32, 200.0f32];
    let tr = [314.0f32, 224.0f32];
    let bl = [104.0f32, 226.0f32];
    let br = [274.0f32, 252.0f32];
    let lerp2 = |a2: [f32; 2], b2: [f32; 2], u: f32| -> [f32; 2] {
        [a2[0] + (b2[0] - a2[0]) * u, a2[1] + (b2[1] - a2[1]) * u]
    };

    // 1. Vibrant red front-side chassis depth panel (`y + 16`)
    let front_panel = vec![
        to_screen_raw(bl[0], bl[1]),
        to_screen_raw(br[0], br[1]),
        to_screen_raw(br[0], br[1] + 16.0),
        to_screen_raw(bl[0], bl[1] + 16.0),
    ];
    painter.add(egui::Shape::convex_polygon(front_panel.clone(), red_front, Stroke::NONE));
    painter.add(egui::Shape::closed_line(front_panel, Stroke::new((2.2 * sc).max(0.95), ink)));

    let side_panel = vec![
        to_screen_raw(br[0], br[1]),
        to_screen_raw(tr[0], tr[1]),
        to_screen_raw(tr[0], tr[1] + 15.0),
        to_screen_raw(br[0], br[1] + 16.0),
    ];
    painter.add(egui::Shape::convex_polygon(side_panel.clone(), red_top, Stroke::NONE));
    painter.add(egui::Shape::closed_line(side_panel, Stroke::new((2.0 * sc).max(0.9), ink)));

    // 2. Red top bezel & keyboard bed
    let top_deck = vec![
        to_screen_raw(tl[0], tl[1]),
        to_screen_raw(tr[0], tr[1]),
        to_screen_raw(br[0], br[1]),
        to_screen_raw(bl[0], bl[1]),
    ];
    painter.add(egui::Shape::convex_polygon(top_deck.clone(), red_top, Stroke::NONE));
    painter.add(egui::Shape::closed_line(top_deck, Stroke::new((2.2 * sc).max(0.95), ink)));

    // 3. 7 crisp isometric white piano keys (illuminating cleanly as Mochi plays!)
    let tap_step = (bp * 2.0).floor() as usize;
    let active_l = tap_step % 3;
    let active_r = 4 + (tap_step / 2) % 3;
    let key_back_l = lerp2(tl, bl, 0.14);
    let key_back_r = lerp2(tr, br, 0.14);
    let key_front_l = lerp2(tl, bl, 0.72);
    let key_front_r = lerp2(tr, br, 0.72);
    let num_keys = 7usize;
    for k in 0..num_keys {
        let u0 = k as f32 / num_keys as f32;
        let u1 = (k + 1) as f32 / num_keys as f32;
        let p0 = lerp2(key_back_l, key_back_r, u0);
        let p1 = lerp2(key_back_l, key_back_r, u1);
        let p2 = lerp2(key_front_l, key_front_r, u1);
        let p3 = lerp2(key_front_l, key_front_r, u0);
        let fill = if k == active_l || k == active_r { pressed_key } else { white_key };
        let quad_pts = vec![
            to_screen_raw(p0[0], p0[1]),
            to_screen_raw(p1[0], p1[1]),
            to_screen_raw(p2[0], p2[1]),
            to_screen_raw(p3[0], p3[1]),
        ];
        painter.add(egui::Shape::convex_polygon(quad_pts.clone(), fill, Stroke::NONE));
        painter.add(egui::Shape::closed_line(quad_pts, Stroke::new((1.5 * sc).max(0.75), ink)));
    }

    // 4. Raised dark-charcoal black sharp/flat keys (2-group + 3-group, skipping E-F gap!)
    let bk_front_l = lerp2(tl, bl, 0.48);
    let bk_front_r = lerp2(tr, br, 0.48);
    for &bk_idx in &[0usize, 1, 3, 4, 5] {
        let u_mid = (bk_idx as f32 + 0.96) / num_keys as f32;
        let u0 = (u_mid - 0.042).max(0.02);
        let u1 = (u_mid + 0.042).min(0.98);
        let p0 = lerp2(key_back_l, key_back_r, u0);
        let p1 = lerp2(key_back_l, key_back_r, u1);
        let p2 = lerp2(bk_front_l, bk_front_r, u1);
        let p3 = lerp2(bk_front_l, bk_front_r, u0);
        let quad_pts = vec![
            to_screen_raw(p0[0], p0[1] - 2.0),
            to_screen_raw(p1[0], p1[1] - 2.0),
            to_screen_raw(p2[0], p2[1] - 2.0),
            to_screen_raw(p3[0], p3[1] - 2.0),
        ];
        painter.add(egui::Shape::convex_polygon(quad_pts.clone(), black_key, Stroke::NONE));
        painter.add(egui::Shape::closed_line(quad_pts, Stroke::new((1.4 * sc).max(0.7), ink)));
    }

    // 5. Three iconic white rotary synth knobs on the red front control rail (1 left, 2 right — matching Image 3!)
    for &u in &[0.08f32, 0.72, 0.84] {
        let kp = lerp2(bl, br, u);
        let kc = to_screen_raw(kp[0] + 6.0, kp[1] - 4.0);
        paint_ellipse_filled(painter, kc, (7.0 * sc).max(2.0), (4.4 * sc).max(1.3), white_knob);
        paint_ellipse_stroke(painter, kc, (7.0 * sc).max(2.0), (4.4 * sc).max(1.3), Stroke::new((1.6 * sc).max(0.75), ink));
    }

    // 6. Bongo Cat alternating tapping paws hovering & striking the piano keys (showing pink toe pads when lifted!)
    let tap_sin = (bp * 2.0 * TAU).sin();
    let l_up = (tap_sin * 0.5 + 0.5).clamp(0.0, 1.0);
    let r_up = ((-tap_sin) * 0.5 + 0.5).clamp(0.0, 1.0);
    let paw_l_pos = to_body(164.0 + (t * 3.0).sin() * 8.0, 212.0 - l_up * 22.0);
    let paw_r_pos = to_body(252.0 - (t * 3.0).sin() * 8.0, 220.0 - r_up * 22.0);
    paint_paw(painter, paw_l_pos, sc * 0.90, 0.95, Color32::WHITE, hex(0xFFB7E4), a);
    paint_paw(painter, paw_r_pos, sc * 0.90, 0.95, Color32::WHITE, hex(0xFFB7E4), a);
}

/// Image 4 (Back layer): Gleaming metallic silver crash cymbal & hi-hat cymbal on chrome stands
/// vibrating and shimmering behind Mochi on every beat!
fn paint_play_drums_back(
    painter: &egui::Painter,
    to_screen_raw: &impl Fn(f32, f32) -> Pos2,
    sc: f32,
    p: f32,
    bp: f32,
    t: f32,
) {
    let a = prop_alpha(p);
    if a <= 0.02 {
        return;
    }
    let chrome = Color32::from_rgba_unmultiplied(216, 222, 236, (242.0 * a) as u8);
    let silver_hi = Color32::from_rgba_unmultiplied(248, 250, 255, (235.0 * a) as u8);
    let ink = Color32::from_rgba_unmultiplied(24, 28, 38, (245.0 * a) as u8);

    // Chrome cymbal stands rising behind left & right shoulders
    painter.line_segment([to_screen_raw(118.0, 124.0), to_screen_raw(124.0, 256.0)], Stroke::new((3.4 * sc).max(1.1), chrome));
    painter.line_segment([to_screen_raw(300.0, 108.0), to_screen_raw(296.0, 254.0)], Stroke::new((3.4 * sc).max(1.1), chrome));

    // Left angled crash cymbal vibrating on crash beats!
    let wobble_l = (t * 24.0).sin() * 2.5;
    let c_l = to_screen_raw(118.0, 126.0 + wobble_l * 0.5);
    paint_ellipse_filled(painter, c_l, 42.0 * sc, 13.5 * sc, chrome);
    paint_ellipse_filled(painter, c_l + vec2(-6.0 * sc, -2.0 * sc), 18.0 * sc, 5.5 * sc, silver_hi);
    paint_ellipse_stroke(painter, c_l, 42.0 * sc, 13.5 * sc, Stroke::new((2.0 * sc).max(0.85), ink));
    painter.circle_filled(c_l, (5.5 * sc).max(1.6), silver_hi);

    // Right hi-hat cymbal pair with metallic top rod & crisp shimmer on upbeat!
    let hihat_gap = (0.5 + 0.5 * (bp * TAU).sin()) * 3.5;
    let c_r = to_screen_raw(300.0, 134.0);
    paint_ellipse_filled(painter, c_r + vec2(0.0, hihat_gap * sc), 38.0 * sc, 11.5 * sc, chrome);
    paint_ellipse_stroke(painter, c_r + vec2(0.0, hihat_gap * sc), 38.0 * sc, 11.5 * sc, Stroke::new((1.8 * sc).max(0.8), ink));
    paint_ellipse_filled(painter, c_r, 38.0 * sc, 11.5 * sc, silver_hi);
    paint_ellipse_stroke(painter, c_r, 38.0 * sc, 11.5 * sc, Stroke::new((2.0 * sc).max(0.85), ink));
    painter.line_segment([to_screen_raw(300.0, 102.0), to_screen_raw(300.0, 134.0)], Stroke::new((2.4 * sc).max(0.9), ink));
}

/// Image 4 (Front layer): Black-and-white acoustic drum kit (snare drum + big kick drum with thumping beater)
/// and Mochi's alternating drumsticks pounding rhythmically with live impact flashes!
fn paint_play_drums_front(
    painter: &egui::Painter,
    to_body: &impl Fn(f32, f32) -> Pos2,
    to_screen_raw: &impl Fn(f32, f32) -> Pos2,
    sc: f32,
    p: f32,
    bp: f32,
    t: f32,
) {
    let a = prop_alpha(p);
    if a <= 0.02 {
        return;
    }
    let ink = Color32::from_rgba_unmultiplied(14, 16, 24, (252.0 * a) as u8);
    let head_white = Color32::from_rgba_unmultiplied(250, 250, 255, (250.0 * a) as u8);
    let chrome = Color32::from_rgba_unmultiplied(204, 212, 228, (245.0 * a) as u8);
    let wood = Color32::from_rgba_unmultiplied(245, 206, 132, (250.0 * a) as u8);

    let beat = bp * TAU;
    let kick_thump = (beat.cos().max(0.0)).powf(2.0);
    let snare_hit = ((-beat.cos()).max(0.0)).powf(2.0);

    // 1. Left black-shell Snare Drum with white top head + chrome lugs & tripod legs
    let sc_x = 136.0f32;
    let sc_y = 216.0 + snare_hit * 2.5;
    painter.line_segment([to_screen_raw(sc_x, sc_y + 22.0), to_screen_raw(sc_x - 20.0, 260.0)], Stroke::new((2.8 * sc).max(1.0), chrome));
    painter.line_segment([to_screen_raw(sc_x, sc_y + 22.0), to_screen_raw(sc_x + 18.0, 260.0)], Stroke::new((2.8 * sc).max(1.0), chrome));
    let snare_body = Rect::from_min_max(to_screen_raw(sc_x - 32.0, sc_y), to_screen_raw(sc_x + 32.0, sc_y + 24.0));
    painter.rect_filled(snare_body, (4.0 * sc).max(1.5), ink);
    painter.rect_stroke(snare_body, (4.0 * sc).max(1.5), Stroke::new((1.8 * sc).max(0.8), chrome), StrokeKind::Middle);
    paint_ellipse_filled(painter, to_screen_raw(sc_x, sc_y), 33.0 * sc, 12.5 * sc, head_white);
    paint_ellipse_stroke(painter, to_screen_raw(sc_x, sc_y), 33.0 * sc, 12.5 * sc, Stroke::new((2.4 * sc).max(0.95), chrome));
    if snare_hit > 0.35 {
        paint_ellipse_stroke(
            painter,
            to_screen_raw(sc_x, sc_y),
            (14.0 + 16.0 * snare_hit) * sc,
            (5.0 + 6.0 * snare_hit) * sc,
            Stroke::new(1.2, Color32::from_rgba_unmultiplied(255, 224, 120, (210.0 * snare_hit * a) as u8)),
        );
    }

    // 2. Right glossy black Kick / Bass Drum with big crisp white resonant front head + kick pedal beater!
    let k_scale = 1.0 + 0.045 * kick_thump;
    let kc = to_screen_raw(264.0, 232.0);
    // Dark cylindrical shell extending slightly left behind the white front head
    paint_ellipse_filled(painter, to_screen_raw(240.0, 232.0), 34.0 * sc * k_scale, 30.0 * sc * k_scale, ink);
    let shell_rect = Rect::from_min_max(to_screen_raw(236.0, 202.0), to_screen_raw(266.0, 261.0));
    painter.rect_filled(shell_rect, 2.0, ink);
    // Crisp white front drumhead with chrome rim & lugs
    paint_ellipse_filled(painter, kc, 32.0 * sc * k_scale, 30.0 * sc * k_scale, head_white);
    paint_ellipse_stroke(painter, kc, 32.0 * sc * k_scale, 30.0 * sc * k_scale, Stroke::new((3.4 * sc).max(1.2), chrome));
    paint_ellipse_stroke(painter, kc, 34.5 * sc * k_scale, 32.5 * sc * k_scale, Stroke::new((1.8 * sc).max(0.8), ink));
    // Animated chrome kick pedal beater striking the front drumhead on bass beats!
    let beater_x = 278.0 - kick_thump * 10.0;
    let beater_y = 236.0 - kick_thump * 6.0;
    painter.line_segment([to_screen_raw(284.0, 260.0), to_screen_raw(beater_x, beater_y)], Stroke::new((2.6 * sc).max(0.95), chrome));
    painter.circle_filled(to_screen_raw(beater_x, beater_y), (5.0 * sc).max(1.5), head_white);
    painter.circle_stroke(to_screen_raw(beater_x, beater_y), (5.0 * sc).max(1.5), Stroke::new((1.6 * sc).max(0.75), ink));

    // 3. Mochi's alternating wooden drumsticks + gripping paws banging snare & cymbals!
    let l_swing = (t * 14.0).sin();
    let r_swing = (t * 14.0 + PI).sin();
    let l_hand = to_body(176.0, 198.0 - l_swing.max(0.0) * 16.0);
    let l_tip = to_screen_raw(136.0, 212.0 - l_swing.max(0.0) * 34.0);
    let r_hand = to_body(244.0, 196.0 - r_swing.max(0.0) * 16.0);
    let r_tip = to_screen_raw(286.0, 162.0 - r_swing.max(0.0) * 28.0);
    painter.line_segment([l_hand, l_tip], Stroke::new((4.2 * sc).max(1.4), wood));
    painter.circle_filled(l_tip, (3.6 * sc).max(1.1), head_white);
    painter.line_segment([r_hand, r_tip], Stroke::new((4.2 * sc).max(1.4), wood));
    painter.circle_filled(r_tip, (3.6 * sc).max(1.1), head_white);
    paint_paw(painter, l_hand, sc * 0.78, 0.92, Color32::WHITE, hex(0xF4ECFF), a);
    paint_paw(painter, r_hand, sc * 0.78, 0.92, Color32::WHITE, hex(0xF4ECFF), a);
}

/// Image 5: Cool Brass Trumpet — gleaming metallic chrome/silver trumpet angled across Mochi's front
/// with 3 pumping vertical valves under Mochi's paws, flared bell & pulsing golden brass sound waves!
fn paint_play_trumpet(
    painter: &egui::Painter,
    to_body: &impl Fn(f32, f32) -> Pos2,
    to_head: &impl Fn(f32, f32) -> Pos2,
    sc: f32,
    p: f32,
    bp: f32,
    t: f32,
) {
    let a = prop_alpha(p);
    if a <= 0.02 {
        return;
    }
    let ink = Color32::from_rgba_unmultiplied(16, 18, 28, (250.0 * a) as u8);
    let chrome = Color32::from_rgba_unmultiplied(244, 246, 255, (250.0 * a) as u8);
    let chrome_mid = Color32::from_rgba_unmultiplied(184, 194, 214, (245.0 * a) as u8);
    let gold_wave = Color32::from_rgba_unmultiplied(255, 214, 92, (235.0 * a) as u8);

    let sway_deg = (bp * TAU).sin() * 3.8;
    let pivot = [196.0f32, 186.0f32];
    let pt = |x: f32, y: f32| -> Pos2 {
        let r = rotate_around([x, y], pivot, sway_deg);
        to_body(r[0], r[1])
    };

    // 1. Curved lower brass/chrome tuning slide loop beneath the main trumpet barrel
    let mut lower_loop = vec![[172.0, 198.0]];
    cubic([172.0, 198.0], [164.0, 224.0], [236.0, 232.0], [244.0, 206.0], 12, &mut lower_loop);
    let loop_scr: Vec<Pos2> = lower_loop.iter().map(|&[x, y]| pt(x, y)).collect();
    painter.add(egui::Shape::line(loop_scr.clone(), Stroke::new((10.0 * sc).max(2.8), ink)));
    painter.add(egui::Shape::line(loop_scr, Stroke::new((5.5 * sc).max(1.6), chrome_mid)));

    // 2. Main sleek chrome trumpet leadpipe & tapered bell cone pointing down-right
    let barrel = vec![
        pt(178.0, 178.0),
        pt(276.0, 196.0),
        pt(298.0, 182.0), // flared upper bell lip
        pt(282.0, 238.0), // flared lower bell lip
        pt(268.0, 212.0),
        pt(176.0, 192.0),
    ];
    paint_center_fan(painter, pt(244.0, 204.0), &barrel, chrome);
    painter.add(egui::Shape::closed_line(barrel, Stroke::new((2.4 * sc).max(0.95), ink)));
    // Crisp dark interior horn shadow strip along underside of the barrel (classic ink aesthetic like Image 5!)
    painter.line_segment([pt(184.0, 189.0), pt(270.0, 208.0)], Stroke::new((3.4 * sc).max(1.1), ink));

    // Wide flared trumpet bell opening on the right (`(290, 210)`) with bold dark acoustic cavity!
    let bell_c = pt(292.0, 210.0);
    paint_ellipse_filled(painter, bell_c, 16.5 * sc, 29.0 * sc, chrome);
    paint_ellipse_stroke(painter, bell_c, 16.5 * sc, 29.0 * sc, Stroke::new((2.6 * sc).max(1.0), ink));
    paint_ellipse_filled(painter, bell_c + vec2(-1.5 * sc, 0.0), 9.5 * sc, 17.5 * sc, ink);
    paint_ellipse_filled(painter, bell_c + vec2(1.5 * sc, -2.0 * sc), 4.0 * sc, 7.5 * sc, chrome_mid);

    // Mouthpiece meeting Mochi's mouth
    painter.line_segment([to_head(202.0, 170.0), pt(178.0, 185.0)], Stroke::new((5.6 * sc).max(1.7), ink));
    painter.line_segment([to_head(202.0, 170.0), pt(178.0, 185.0)], Stroke::new((2.6 * sc).max(0.9), chrome));

    // 3. Three vertical trumpet valves that pump up & down rapidly in sync with the music!
    for v in 0..3 {
        let vx = 204.0 + v as f32 * 13.0;
        let vy = 182.0 + v as f32 * 2.5;
        let press = if ((t * 7.5 + v as f32 * 1.1).sin()) > 0.25 { 5.5 } else { 0.0 };
        // Valve cylinder casing
        let cyl = vec![
            pt(vx - 4.0, vy - 4.0),
            pt(vx + 4.0, vy - 4.0),
            pt(vx + 4.0, vy + 26.0),
            pt(vx - 4.0, vy + 26.0),
        ];
        painter.add(egui::Shape::convex_polygon(cyl.clone(), chrome, Stroke::NONE));
        painter.add(egui::Shape::closed_line(cyl, Stroke::new((1.6 * sc).max(0.75), ink)));
        // Pumping top valve button
        let cap_y = vy - 12.0 + press;
        painter.line_segment([pt(vx, vy - 4.0), pt(vx, cap_y)], Stroke::new((2.4 * sc).max(0.85), ink));
        paint_ellipse_filled(painter, pt(vx, cap_y), (5.0 * sc).max(1.4), (2.8 * sc).max(0.9), chrome);
        paint_ellipse_stroke(painter, pt(vx, cap_y), (5.0 * sc).max(1.4), (2.8 * sc).max(0.9), Stroke::new((1.5 * sc).max(0.7), ink));
    }

    // Mochi's paws pressing the trumpet valves & supporting the lower slide!
    let tap = (t * 9.0).sin() * 3.0;
    paint_paw(painter, pt(216.0, 168.0 + tap), sc * 0.78, 0.88, Color32::WHITE, hex(0xF4ECFF), a);
    paint_paw(painter, pt(196.0, 214.0), sc * 0.76, 0.88, Color32::WHITE, hex(0xF4ECFF), a);

    // 4. Pulsing golden sonic brass waves shooting out of the trumpet bell!
    for k in 0..2 {
        let wf = (t * 1.7 + k as f32 * 0.5).fract();
        let wa = (1.0 - wf) * a;
        let wx = 308.0 + wf * 26.0;
        let wy = 212.0 + wf * 6.0;
        let r = (10.0 + wf * 14.0) * sc;
        let mut arc = Vec::with_capacity(9);
        for i in 0..=8 {
            let ang = -0.78 + (i as f32 / 8.0) * 1.56;
            arc.push(pt(wx, wy) + vec2(ang.cos() * r, ang.sin() * r));
        }
        painter.add(egui::Shape::line(arc, Stroke::new((2.6 * sc).max(1.0), theme::with_alpha(gold_wave, wa))));
    }
}

/// Paint a single delicate pure-white whisker tapering smoothly to a fine tip.
fn paint_tapered_whisker(painter: &egui::Painter, pts: &[Pos2], k: f32) {
    let segs = pts.len().saturating_sub(1);
    if segs == 0 {
        return;
    }
    for i in 0..segs {
        let u = (i as f32 + 0.5) / segs as f32;
        let width = ((1.22 * (1.0 - u).powf(0.82) + 0.30) * k).max(0.35);
        let alpha = 0.84 * (1.0 - u).powf(0.95) + 0.14;
        painter.line_segment(
            [pts[i], pts[i + 1]],
            Stroke::new(width, theme::with_alpha(Color32::WHITE, alpha)),
        );
    }
}

/// Canonical big round Mochi eye dimensions shared identically across ALL standard open-eye states
/// (`Round`, `Glance`, `Sad`, `Grumpy`, `Pounce`, `Startled`, `KaraokeOpen`).
const STD_EYE_RX: f32 = 15.8;
const STD_EYE_RY: f32 = 16.8;

/// Image 6: Ultra-huge adorable round cute eyes (`rx = 22.0, ry = 23.0`, thick luminous colored iris,
/// big glossy dark pupils, crisp white catchlights + pulsing twinkle star).
#[allow(clippy::too_many_arguments)]
fn paint_sparkle_big_eye(
    painter: &egui::Painter,
    center: Pos2,
    sc: f32,
    iris_col: Color32,
    glow_col: Color32,
    gaze_screen: Vec2,
    t: f32,
    phase: f32,
) {
    let rx = 22.0 * sc;
    let ry = 23.0 * sc;
    let twinkle = 0.5 + 0.5 * (t * 6.5 + phase).sin();

    let is_dark_iris = (iris_col.r() as u16 + iris_col.g() as u16 + iris_col.b() as u16) < 96;
    let dark_face = ACTIVE_FUR.with(|c| c.get().has_dark_face());
    // 1. Soft warm luminous halo around the giant eye
    if dark_face {
        paint_ellipse_filled(painter, center, rx * 1.15, ry * 1.15, theme::with_alpha(glow_col, 0.28 + 0.08 * twinkle));
    }
    // 2. Huge bold colored iris ring (matches Image 6!; Black preset gets crisp luminous white rim!)
    paint_ellipse_filled(painter, center, rx, ry, iris_col);
    if is_dark_iris && dark_face {
        paint_ellipse_stroke(painter, center, rx, ry, Stroke::new((3.0 * sc).max(1.25), Color32::WHITE));
    } else if !dark_face {
        paint_ellipse_stroke(painter, center, rx, ry, Stroke::new((2.2 * sc).max(1.0), theme::with_alpha(hex(0x261D1A), 0.86)));
    } else {
        paint_ellipse_filled(
            painter,
            center + vec2(0.0, -ry * 0.12),
            rx * 0.88,
            ry * 0.74,
            theme::with_alpha(theme::lerp_color(iris_col, Color32::WHITE, 0.45), 0.35),
        );
    }

    // 3. Large glossy dark pupil
    let p_rx = rx * 0.72;
    let p_ry = ry * 0.74;
    let max_gx = (rx - p_rx - 0.6 * sc).max(0.2);
    let max_gy = (ry - p_ry - 0.6 * sc).max(0.2);
    let glen = gaze_screen.length().max(1.0);
    let g_clamped = gaze_screen / glen;
    let pupil_c = center + vec2(g_clamped.x * max_gx, g_clamped.y * max_gy);
    paint_ellipse_filled(painter, pupil_c, p_rx, p_ry, hex(0x050611));

    // 4. Crisp shimmering catchlights + tiny 4-point twinkle star
    paint_ellipse_filled(
        painter,
        pupil_c + vec2(p_rx * 0.34, -p_ry * 0.24),
        (3.8 * sc).max(1.3),
        (3.5 * sc).max(1.2),
        Color32::WHITE,
    );
    let star_c = pupil_c + vec2(-p_rx * 0.30, -p_ry * 0.32);
    let sr = (2.4 * sc * (0.80 + 0.38 * twinkle)).max(0.95);
    let st_star = Stroke::new((1.15 * sc).max(0.75), theme::with_alpha(Color32::WHITE, 0.84 + 0.16 * twinkle));
    painter.line_segment([star_c + vec2(-sr, 0.0), star_c + vec2(sr, 0.0)], st_star);
    painter.line_segment([star_c + vec2(0.0, -sr), star_c + vec2(0.0, sr)], st_star);
    painter.circle_filled(
        pupil_c + vec2(-p_rx * 0.24, p_ry * 0.36),
        (1.65 * sc).max(0.75),
        theme::with_alpha(Color32::WHITE, 0.90),
    );
}

/// Image 5: Adorable huge thin-rimmed dark eyes with big crisp white HEARTS (`♥`) sparkling inside!
#[allow(clippy::too_many_arguments)]
fn paint_heart_sparkle_eye(
    painter: &egui::Painter,
    center: Pos2,
    sc: f32,
    iris_col: Color32,
    glow_col: Color32,
    t: f32,
    phase: f32,
) {
    let rx = 21.0 * sc;
    let ry = 22.0 * sc;
    let pulse = 1.0 + 0.06 * (t * 6.0 + phase).sin();
    let is_dark_iris = (iris_col.r() as u16 + iris_col.g() as u16 + iris_col.b() as u16) < 96;
    let dark_face = ACTIVE_FUR.with(|c| c.get().has_dark_face());
    if dark_face {
        paint_ellipse_filled(painter, center, rx * 1.14, ry * 1.14, theme::with_alpha(glow_col, 0.26));
    }
    paint_ellipse_filled(painter, center, rx, ry, iris_col);
    if is_dark_iris && dark_face {
        paint_ellipse_stroke(painter, center, rx, ry, Stroke::new((2.8 * sc).max(1.2), Color32::WHITE));
    } else if !dark_face {
        paint_ellipse_stroke(painter, center, rx, ry, Stroke::new((2.1 * sc).max(0.95), theme::with_alpha(hex(0x261D1A), 0.86)));
    }
    paint_ellipse_filled(painter, center, rx * 0.85, ry * 0.86, hex(0x050611));

    // Crisp gleaming white heart (`♥`) nestled at the top of the glossy black eye
    let hc = center + vec2(0.0, -ry * 0.28);
    let hs = (5.4 * sc * pulse).max(1.8);
    let l_lobe = hc + vec2(-hs * 0.50, -hs * 0.16);
    let r_lobe = hc + vec2(hs * 0.50, -hs * 0.16);
    painter.circle_filled(l_lobe, hs * 0.54, Color32::WHITE);
    painter.circle_filled(r_lobe, hs * 0.54, Color32::WHITE);
    painter.add(egui::Shape::convex_polygon(
        vec![
            hc + vec2(-hs * 0.98, 0.0),
            hc + vec2(hs * 0.98, 0.0),
            hc + vec2(0.0, hs * 1.12),
        ],
        Color32::WHITE,
        Stroke::NONE,
    ));
    // Lower glossy pearl catchlight
    painter.circle_filled(center + vec2(rx * 0.40, ry * 0.42), (2.2 * sc).max(0.85), Color32::WHITE);
}

#[allow(clippy::too_many_arguments)]
fn paint_eyes(
    painter: &egui::Painter,
    to_face: &impl Fn(f32, f32) -> Pos2,
    sc: f32,
    eyes: Eyes,
    eye_color: EyeColor,
    fur: FurSkin,
    song_accent: Option<Color32>,
    blink_l: f32,
    blink_r: f32,
    gaze_screen: Vec2,
    _glow_col: Color32,
    t: f32,
) {
    let w = (3.8 * sc).max(1.45);
    let ((iris_l, glow_l), (iris_r, glow_r)) = eye_color.resolve_colors(song_accent);
    let dark_face = fur.has_dark_face();
    let ink = fur.face_ink();
    let fur_lid = fur.brow_fill();
    // Cat-Cursor-proportioned big eye centers flanking Mochi's cute `ω` mouth.
    const L_EYE: (f32, f32) = (167.0, 165.0);
    const R_EYE: (f32, f32) = (247.0, 153.0);

    let paint_std_open_pair = |bl: f32, br: f32, gaze: Vec2| {
        paint_cat_cursor_eye(
            painter,
            to_face(L_EYE.0, L_EYE.1),
            sc,
            STD_EYE_RX,
            STD_EYE_RY,
            1.0,
            bl,
            gaze,
            1.0,
            iris_l,
            glow_l,
            Color32::WHITE,
            false,
            fur_lid,
            dark_face,
        );
        paint_cat_cursor_eye(
            painter,
            to_face(R_EYE.0, R_EYE.1),
            sc,
            STD_EYE_RX,
            STD_EYE_RY,
            1.0,
            br,
            gaze,
            1.0,
            iris_r,
            glow_r,
            Color32::WHITE,
            false,
            fur_lid,
            dark_face,
        );
    };

    match eyes {
        Eyes::Round | Eyes::KaraokeOpen => {
            paint_std_open_pair(blink_l, blink_r, gaze_screen);
        }
        Eyes::Pounce | Eyes::Startled => {
            paint_std_open_pair(0.0, 0.0, gaze_screen);
        }
        Eyes::Glance => {
            paint_std_open_pair(blink_l, blink_r, vec2(0.85, -0.35));
        }
        Eyes::Chill | Eyes::Love => {
            let col = if dark_face {
                if eyes == Eyes::Love { Color32::WHITE } else { hex(0xF4ECFF) }
            } else {
                ink
            };
            let lift = if eyes == Eyes::Love { 16.5 } else { 11.5 };
            for (x0, y0, cx, cy, x1, y1) in [
                (L_EYE.0 - 14.5, L_EYE.1 + 2.0, L_EYE.0, L_EYE.1 + 2.0 - lift, L_EYE.0 + 14.5, L_EYE.1 + 1.0),
                (R_EYE.0 - 14.5, R_EYE.1 + 2.0, R_EYE.0, R_EYE.1 + 2.0 - lift, R_EYE.0 + 14.5, R_EYE.1 + 1.0),
            ] {
                let mut pts = vec![[x0, y0]];
                quad([x0, y0], [cx, cy], [x1, y1], 8, &mut pts);
                painter.add(egui::Shape::line(pts.iter().map(|&[x, y]| to_face(x, y)).collect(), Stroke::new(w, col)));
            }
        }
        Eyes::Edm => {
            painter.add(egui::Shape::line(
                vec![to_face(L_EYE.0 - 12.0, L_EYE.1 - 9.0), to_face(L_EYE.0 + 10.0, L_EYE.1), to_face(L_EYE.0 - 12.0, L_EYE.1 + 9.0)],
                Stroke::new(w, ink),
            ));
            painter.add(egui::Shape::line(
                vec![to_face(R_EYE.0 + 12.0, R_EYE.1 - 9.0), to_face(R_EYE.0 - 10.0, R_EYE.1), to_face(R_EYE.0 + 12.0, R_EYE.1 + 9.0)],
                Stroke::new(w, ink),
            ));
        }
        Eyes::Sad => {
            // Cute pitiful teary eyes ("🥺"): identical canonical big round eyes, NO floating brow sticks above,
            // shimmering watery tear meniscus pooled along the LOWER rim of each eye, and real glistening
            // teardrops welling up at the bottom-outer corners and rolling gently down Mochi's cheeks!
            paint_std_open_pair(blink_l, blink_r, vec2(gaze_screen.x * 0.35, 0.28));
            paint_sad_lower_tears(painter, to_face, sc, L_EYE, blink_l, -1.0, t, 0.0);
            paint_sad_lower_tears(painter, to_face, sc, R_EYE, blink_r, 1.0, t, 0.5);
        }
        Eyes::Sleep | Eyes::Spatial => {
            let (col, dip) = if !dark_face {
                (fur.soft_face_ink(), if eyes == Eyes::Spatial { 14.0 } else { 6.5 })
            } else if eyes == Eyes::Spatial {
                (hex(0xF4ECFF), 14.0)
            } else {
                (hex(0xC49BFF), 6.5)
            };
            for (x0, y0, x1, y1) in [
                (L_EYE.0 - 14.5, L_EYE.1, L_EYE.0 + 14.5, L_EYE.1 - 1.0),
                (R_EYE.0 - 14.5, R_EYE.1, R_EYE.0 + 14.5, R_EYE.1 - 1.0),
            ] {
                let mut pts = vec![[x0, y0]];
                quad([x0, y0], [(x0 + x1) * 0.5, y0 + dip], [x1, y1], 8, &mut pts);
                painter.add(egui::Shape::line(pts.iter().map(|&[x, y]| to_face(x, y)).collect(), Stroke::new(w * 0.92, col)));
            }
        }
        Eyes::Offline => {
            let st = Stroke::new(w, if dark_face { hex(0x94B8FF) } else { hex(0x4560B8) });
            for (cx, cy) in [L_EYE, R_EYE] {
                painter.line_segment([to_face(cx - 10.0, cy - 10.0), to_face(cx + 10.0, cy + 10.0)], st);
                painter.line_segment([to_face(cx + 10.0, cy - 10.0), to_face(cx - 10.0, cy + 10.0)], st);
            }
        }
        Eyes::Grumpy => {
            // Mathematically clipped grumpy semi-ellipse eyes (zero opaque forehead lid blocks on patterned skins!).
            paint_grumpy_eye(painter, to_face(L_EYE.0, L_EYE.1), sc, 1.0, gaze_screen, iris_l, glow_l, dark_face);
            paint_grumpy_eye(painter, to_face(R_EYE.0, R_EYE.1), sc, -1.0, gaze_screen, iris_r, glow_r, dark_face);
        }
        Eyes::Starstruck => {
            let star_col = if dark_face { Color32::WHITE } else { hex(0xFFAF24) };
            for (cx, cy) in [L_EYE, R_EYE] {
                let star = vec![
                    to_face(cx, cy - 17.5),
                    to_face(cx + 4.5, cy - 4.5),
                    to_face(cx + 17.5, cy),
                    to_face(cx + 4.5, cy + 4.5),
                    to_face(cx, cy + 17.5),
                    to_face(cx - 4.5, cy + 4.5),
                    to_face(cx - 17.5, cy),
                    to_face(cx - 4.5, cy - 4.5),
                ];
                painter.add(egui::Shape::convex_polygon(vec![star[0], star[1], star[4], star[7]], star_col, Stroke::NONE));
                painter.add(egui::Shape::convex_polygon(vec![star[2], star[3], star[6], star[5]], star_col, Stroke::NONE));
                if !dark_face {
                    painter.add(egui::Shape::closed_line(star, Stroke::new((1.5 * sc).max(0.75), hex(0x261D1A))));
                }
            }
        }
        Eyes::DiscoShades => {
            // Sleek neon rectangular disco sunglasses scaled cleanly over the big eyes.
            let sheen_u = (t * 0.95).fract();
            let lenses = [
                (169.0f32, 162.0f32, hex(0x5E8BFF), hex(0xF4ECFF)),
                (246.0f32, 152.0f32, hex(0xC49BFF), hex(0xF396D8)),
            ];
            painter.line_segment(
                [to_face(197.0, 157.0), to_face(218.0, 155.0)],
                Stroke::new((3.4 * sc).max(1.2), hex(0xF4ECFF)),
            );
            for (cx, cy, g_col, rim_col) in lenses {
                let c = to_face(cx, cy);
                let sz = vec2(56.0 * sc, 33.0 * sc);
                let rect = Rect::from_center_size(c, sz);
                let rad = (8.5 * sc).max(2.4);
                painter.rect_stroke(rect.expand(0.7), rad + 0.7, Stroke::new((4.0 * sc).max(1.4), theme::with_alpha(g_col, 0.38)), StrokeKind::Middle);
                painter.rect_filled(rect, rad, Color32::from_rgba_unmultiplied(8, 12, 36, 232));
                let gx = rect.left() + rect.width() * (0.15 + 0.72 * sheen_u);
                let glint_a = (sheen_u * PI).sin().clamp(0.0, 1.0) * 0.72;
                if glint_a > 0.08 {
                    let p0 = pos2((gx - rect.width() * 0.14).max(rect.left() + 1.5), rect.bottom() - 1.5);
                    let p1 = pos2((gx + rect.width() * 0.12).min(rect.right() - 1.5), rect.top() + 1.5);
                    painter.line_segment([p0, p1], Stroke::new((3.0 * sc).max(1.1), theme::with_alpha(Color32::WHITE, glint_a)));
                }
                painter.rect_stroke(rect, rad, Stroke::new((2.5 * sc).max(1.05), rim_col), StrokeKind::Middle);
            }
            let sp_a = 0.45 + 0.55 * ((t * 4.5).sin() * 0.5 + 0.5);
            let sc_p = to_face(272.0, 136.0);
            let sr = (4.8 * sc).max(1.4);
            let st_sp = Stroke::new(0.85, theme::with_alpha(Color32::WHITE, sp_a));
            painter.line_segment([sc_p + vec2(-sr, 0.0), sc_p + vec2(sr, 0.0)], st_sp);
            painter.line_segment([sc_p + vec2(0.0, -sr), sc_p + vec2(0.0, sr)], st_sp);
        }
        Eyes::KaraokeSoul => {
            // Expressive downward-curved closed eyes (`︶ ︶`) scaled to match the big eyes.
            for (x0, y0, x1, y1) in [
                (L_EYE.0 - 15.0, L_EYE.1, L_EYE.0 + 15.0, L_EYE.1 - 1.0),
                (R_EYE.0 - 15.0, R_EYE.1, R_EYE.0 + 15.0, R_EYE.1 - 1.0),
            ] {
                let mut pts = vec![[x0, y0]];
                quad([x0, y0], [(x0 + x1) * 0.5, y0 + 14.5], [x1, y1], 8, &mut pts);
                let scr: Vec<Pos2> = pts.iter().map(|&[x, y]| to_face(x, y)).collect();
                if dark_face {
                    painter.add(egui::Shape::line(scr.clone(), Stroke::new(w * 2.0, theme::with_alpha(hex(0xFFA6D6), 0.28))));
                }
                painter.add(egui::Shape::line(scr, Stroke::new(w * 1.05, ink)));
            }
        }
        Eyes::SparkleBig => {
            // Image 6: Huge close-set round eyes + tiny cute pink nose dot right between them!
            paint_sparkle_big_eye(painter, to_face(174.0, 162.0), sc, iris_l, glow_l, gaze_screen, t, 0.0);
            paint_sparkle_big_eye(painter, to_face(242.0, 154.0), sc, iris_r, glow_r, gaze_screen, t, 1.8);
            painter.circle_filled(to_face(208.0, 163.0), (2.4 * sc).max(0.95), hex(0xF396D8));
        }
        Eyes::HeartSparkle => {
            // Image 5: Huge dark glossy eyes with glowing iris rims & crisp white HEARTS inside!
            paint_heart_sparkle_eye(painter, to_face(174.0, 162.0), sc, iris_l, glow_l, t, 0.0);
            paint_heart_sparkle_eye(painter, to_face(242.0, 154.0), sc, iris_r, glow_r, t, 1.5);
            painter.circle_filled(to_face(208.0, 163.0), (2.2 * sc).max(0.9), hex(0xF396D8));
        }
        Eyes::WaterfallCry => {
            // Image 10: Tightly squeezed shut dramatic crying eyes (`︵ ︵`) above the twin tear waterfalls!
            for (x0, y0, x1, y1) in [
                (L_EYE.0 - 16.0, L_EYE.1 + 2.0, L_EYE.0 + 16.0, L_EYE.1 + 1.0),
                (R_EYE.0 - 16.0, R_EYE.1 + 2.0, R_EYE.0 + 16.0, R_EYE.1 + 1.0),
            ] {
                let mut pts = vec![[x0, y0]];
                quad([x0, y0], [(x0 + x1) * 0.5, y0 - 11.0], [x1, y1], 8, &mut pts);
                painter.add(egui::Shape::line(pts.iter().map(|&[x, y]| to_face(x, y)).collect(), Stroke::new(w * 1.05, ink)));
            }
        }
    }
}

/// Paint shimmering welled-up tears pooled along the LOWER rim of one eye + a glistening vector
/// teardrop that swells right under the lower eyelid and rolls softly down Mochi's cheek.
#[allow(clippy::too_many_arguments)]
fn paint_sad_lower_tears(
    painter: &egui::Painter,
    to_face: &impl Fn(f32, f32) -> Pos2,
    sc: f32,
    eye_svg: (f32, f32),
    blink_amt: f32,
    side_sign: f32, // -1.0 left eye, +1.0 right eye
    t: f32,
    phase_offset: f32,
) {
    let c = blink_amt.clamp(0.0, 1.0);
    let eye_c = to_face(eye_svg.0, eye_svg.1);
    let rx = STD_EYE_RX * sc;
    let ry = STD_EYE_RY * sc;
    let shimmer = 0.5 + 0.5 * (t * 6.2 + phase_offset * TAU).sin();

    // 1. Welled-up shimmering watery tear meniscus strictly along the BOTTOM rim of the eye!
    let lid_shift_y = STD_EYE_RY * 0.34 * c * sc;
    if c < 0.78 {
        let vis = (1.0 - c / 0.78).clamp(0.0, 1.0);
        let pool_c = eye_c + vec2(0.0, lid_shift_y);
        let cur_ry = (ry * (1.0 - 0.90 * c)).max(1.3 * sc);
        let cur_rx = rx * (1.0 + 0.085 * c);
        // Smooth crescent along lower rim (`angle 0.14*PI .. 0.86*PI`).
        let mut outer_arc = Vec::with_capacity(11);
        let mut inner_arc = Vec::with_capacity(11);
        for i in 0..=10 {
            let u = i as f32 / 10.0;
            let ang = 0.14 * PI + u * 0.72 * PI;
            let (sa, ca) = ang.sin_cos();
            let belly = (u * PI).sin();
            outer_arc.push(pos2(pool_c.x + ca * cur_rx * 0.96, pool_c.y + sa * cur_ry * 1.02));
            inner_arc.push(pos2(
                pool_c.x + ca * cur_rx * 0.76,
                pool_c.y + sa * cur_ry * (0.48 + 0.10 * shimmer * belly),
            ));
        }
        // Build clean quad-strip mesh for the lower-rim watery crescent.
        let water_col = Color32::from_rgba_unmultiplied(120, 202, 255, (215.0 * vis) as u8);
        let foam_col = Color32::from_rgba_unmultiplied(226, 246, 255, (235.0 * vis) as u8);
        let mut mesh = egui::Mesh::default();
        for i in 0..outer_arc.len() {
            mesh.vertices.push(egui::epaint::Vertex { pos: outer_arc[i], uv: Pos2::ZERO, color: water_col });
            mesh.vertices.push(egui::epaint::Vertex { pos: inner_arc[i], uv: Pos2::ZERO, color: foam_col });
        }
        for i in 0..(outer_arc.len() - 1) as u32 {
            let a = i * 2;
            mesh.indices.extend_from_slice(&[a, a + 1, a + 3, a, a + 3, a + 2]);
        }
        painter.add(egui::Shape::mesh(mesh));
        // Tiny glistening specular highlight dancing on the lower watery rim.
        let glint_pos = pos2(
            pool_c.x + side_sign * cur_rx * 0.24,
            pool_c.y + cur_ry * (0.64 + 0.06 * shimmer),
        );
        painter.circle_filled(
            glint_pos,
            (1.6 * sc * (0.85 + 0.25 * shimmer)).max(0.75),
            Color32::from_rgba_unmultiplied(255, 255, 255, (242.0 * vis) as u8),
        );
    } else {
        // When eye squeezes shut in a blink, a delicate gleaming tear sheen sits right UNDER the closed lid!
        let under_c = eye_c + vec2(side_sign * rx * 0.42, lid_shift_y + 2.2 * sc);
        painter.circle_filled(under_c, (2.4 * sc).max(1.0), Color32::from_rgba_unmultiplied(145, 214, 255, 210));
        painter.circle_filled(under_c + vec2(-0.4, -0.4), (1.1 * sc).max(0.55), Color32::from_rgba_unmultiplied(255, 255, 255, 235));
    }

    // 2. Glistening teardrop welling up at the LOWER-OUTER corner & rolling softly down the cheek!
    let u = ((t / 2.55) + phase_offset).fract();
    if u < 0.90 {
        let root_x = eye_svg.0 + side_sign * 8.2;
        let root_y = eye_svg.1 + 14.8;
        let (fall_svg, size_s, alpha) = if u < 0.36 {
            // Welling up & swelling right under the lower rim of the eye
            let k = theme::smootherstep(u / 0.36);
            let wob = (u * TAU * 3.0).sin() * 0.5;
            (wob.max(0.0), 0.45 + 0.60 * k, (k * 1.4).clamp(0.0, 1.0))
        } else {
            // Detaching & rolling softly down the cheek, crisp then fading cleanly out
            let f = ((u - 0.36) / 0.54).clamp(0.0, 1.0);
            let fall = f.powf(1.65) * 44.0;
            let a = if f < 0.48 { 1.0 } else { 1.0 - theme::smootherstep((f - 0.48) / 0.52) };
            (fall, 1.05 - 0.22 * f, a)
        };
        if alpha > 0.02 {
            let drop_pos = to_face(root_x + side_sign * fall_svg * 0.05, root_y + fall_svg);
            paint_teardrop(painter, drop_pos, (4.8 * sc * size_s).max(1.35), alpha);
        }
    }
}

/// Crisp glistening vector teardrop (pointed top tail + round watery belly + specular highlight).
fn paint_teardrop(painter: &egui::Painter, tip_pos: Pos2, radius: f32, alpha: f32) {
    let c = tip_pos + vec2(0.0, radius * 1.15);
    let mut pts = Vec::with_capacity(14);
    pts.push(tip_pos);
    // Right flank curving down into rounded lower belly and back up left flank.
    for i in 1..=12 {
        let u = i as f32 / 12.0;
        let ang = -0.35 * PI + u * 1.70 * PI;
        let (sa, ca) = ang.sin_cos();
        let pinch = if !(0.18..=0.82).contains(&u) { 0.74 } else { 1.0 };
        pts.push(pos2(c.x + ca * radius * 0.88 * pinch, c.y + sa * radius));
    }
    let glow_col = Color32::from_rgba_unmultiplied(110, 198, 255, (72.0 * alpha) as u8);
    let body_col = Color32::from_rgba_unmultiplied(134, 212, 255, (235.0 * alpha) as u8);
    let edge_col = Color32::from_rgba_unmultiplied(222, 245, 255, (220.0 * alpha) as u8);
    painter.circle_filled(c, radius * 1.25, glow_col);
    paint_center_fan(painter, c, &pts, body_col);
    painter.add(egui::Shape::closed_line(pts, Stroke::new(0.75, edge_col)));
    painter.circle_filled(
        c + vec2(-radius * 0.28, -radius * 0.18),
        (radius * 0.30).max(0.6),
        Color32::from_rgba_unmultiplied(255, 255, 255, (245.0 * alpha) as u8),
    );
}

fn paint_mouth(painter: &egui::Painter, to_face: &impl Fn(f32, f32) -> Pos2, sc: f32, mouth: Mouth, fur: FurSkin, t: f32) {
    let w = (2.5 * sc).max(1.05);
    let dark_face = fur.has_dark_face();
    let ink = fur.face_ink();
    let soft_ink = fur.soft_face_ink();
    match mouth {
        Mouth::W => {
            let mut pts = vec![[200.0, 165.0]];
            quad([200.0, 165.0], [204.0, 171.5], [208.0, 166.0], 5, &mut pts);
            quad([208.0, 166.0], [212.0, 171.5], [216.0, 163.5], 5, &mut pts);
            painter.add(egui::Shape::line(pts.iter().map(|&[x, y]| to_face(x, y)).collect(), Stroke::new(w, ink)));
        }
        Mouth::Open => {
            painter.add(egui::Shape::convex_polygon(
                vec![to_face(201.0, 164.0), to_face(216.0, 162.0), to_face(208.5, 173.0)],
                if dark_face { Color32::WHITE } else { hex(0xF38CB8) },
                Stroke::NONE,
            ));
            if !dark_face {
                painter.add(egui::Shape::closed_line(
                    vec![to_face(201.0, 164.0), to_face(216.0, 162.0), to_face(208.5, 173.0)],
                    Stroke::new((1.6 * sc).max(0.8), ink),
                ));
            }
        }
        Mouth::Sad => {
            // Delicate cute quivering kitten pout (`︵`) that trembles softly during sniffles.
            let sob_cyc = (t / 2.7).fract();
            let quiver = if (0.68..=0.94).contains(&sob_cyc) {
                let u = (sob_cyc - 0.68) / 0.26;
                (u * TAU * 4.5).sin() * (u * PI).sin() * 0.85
            } else {
                0.0
            };
            let mut pts = vec![[202.5, 170.5 + quiver * 0.4]];
            quad(
                [202.5, 170.5 + quiver * 0.4],
                [208.5 + quiver * 0.3, 165.2 - quiver * 0.5],
                [214.5, 169.8 + quiver * 0.4],
                6,
                &mut pts,
            );
            painter.add(egui::Shape::line(
                pts.iter().map(|&[x, y]| to_face(x, y)).collect(),
                Stroke::new(w * 0.92, soft_ink),
            ));
        }
        Mouth::Grumpy => {
            let mut pts = vec![[201.0, 171.0]];
            quad([201.0, 171.0], [208.5, 164.0], [216.0, 170.0], 6, &mut pts);
            painter.add(egui::Shape::line(
                pts.iter().map(|&[x, y]| to_face(x, y)).collect(),
                Stroke::new(w, if dark_face { hex(0xFFA6D6) } else { hex(0xC9467A) }),
            ));
        }
        Mouth::Sleep => {
            paint_ellipse_stroke(
                painter,
                to_face(208.5, 168.0),
                3.2 * sc,
                2.4 * sc,
                Stroke::new(w * 0.85, if dark_face { hex(0xC49BFF) } else { soft_ink }),
            );
        }
        Mouth::Wavy => {
            let pts = [
                to_face(199.0, 167.0),
                to_face(203.5, 164.0),
                to_face(208.0, 167.0),
                to_face(213.0, 169.0),
                to_face(217.0, 165.0),
            ];
            painter.add(egui::Shape::line(
                pts.to_vec(),
                Stroke::new(w, if dark_face { hex(0x94B8FF) } else { ink }),
            ));
        }
        Mouth::SingO => {
            paint_ellipse_filled(painter, to_face(208.5, 168.0), 5.0 * sc, 6.6 * sc, if dark_face { hex(0x07091C) } else { hex(0xE87AA8) });
            paint_ellipse_stroke(painter, to_face(208.5, 168.0), 5.0 * sc, 6.6 * sc, Stroke::new(w, ink));
        }
        Mouth::KaraokeO => {
            let c = to_face(206.0, 171.0);
            paint_ellipse_filled(painter, c, 9.2 * sc, 10.6 * sc, theme::with_alpha(hex(0xFFA6D6), 0.30));
            paint_ellipse_filled(painter, c, 6.6 * sc, 7.8 * sc, hex(0xF396D8));
            paint_ellipse_stroke(painter, c, 6.6 * sc, 7.8 * sc, Stroke::new((w * 1.05).max(1.1), ink));
        }
        Mouth::KaraokeSmile => {
            let mut pts = vec![[198.0, 165.0], [217.0, 163.0]];
            quad([217.0, 163.0], [208.0, 180.0], [198.0, 165.0], 8, &mut pts);
            let scr: Vec<Pos2> = pts.iter().map(|&[x, y]| to_face(x, y)).collect();
            painter.add(egui::Shape::convex_polygon(scr.clone(), hex(0xF396D8), Stroke::NONE));
            painter.add(egui::Shape::closed_line(scr, Stroke::new((w * 1.0).max(1.05), ink)));
        }
        Mouth::Wail => {
            // Image 10: Wide dramatic open wailing crimson-pink mouth with tiny cute white cat fangs!
            let mc = to_face(208.0, 174.0);
            paint_ellipse_filled(painter, mc, 11.5 * sc, 10.5 * sc, hex(0x962038));
            paint_ellipse_filled(painter, mc + vec2(0.0, 3.2 * sc), 7.5 * sc, 4.6 * sc, hex(0xFF7B9C));
            paint_ellipse_stroke(painter, mc, 11.5 * sc, 10.5 * sc, Stroke::new((2.2 * sc).max(0.95), ink));
            // Two tiny white fangs at top left/right of the wailing mouth
            for fx in [-5.5f32, 5.5] {
                painter.add(egui::Shape::convex_polygon(
                    vec![
                        to_face(208.0 + fx - 2.2, 165.5),
                        to_face(208.0 + fx + 2.2, 165.5),
                        to_face(208.0 + fx, 171.5),
                    ],
                    Color32::WHITE,
                    Stroke::NONE,
                ));
            }
        }
    }
}

// ================================================================== Tests

#[cfg(test)]
mod tests {
    use super::*;

    fn base_sig() -> Signals {
        Signals {
            playing: false,
            buffering: false,
            offline: false,
            searching: false,
            shazam_listening: false,
            lyrics_open: false,
            spatial_or_ai: false,
            sleep_timer_on: false,
            track_id_hash: 1,
            bass_energy: 0.0,
            mid_energy: 0.0,
            high_energy: 0.0,
            overall_energy: 0.0,
            local_hour: 14,
            is_late_night: false,
            window_focused: true,
            user_interacted: false,
            poster_rim: None,
            song_accent: None,
        }
    }

    #[test]
    fn poster_harmonized_rim_maps_mochi_aura_to_cover_accent() {
        let base = mood_spec(Mood::Idle);
        let poster = Color32::from_rgb(240, 168, 72);
        let tinted = poster_harmonized_spec(base, poster);
        assert_eq!(tinted.glow, poster);
        assert_eq!(tinted.rim[1], poster);
        assert_eq!(tinted.belly[0], poster);
        assert_eq!(tinted.blush, base.blush);
    }

    #[test]
    fn mood_priority_maps_every_muziz_state_correctly() {
        let mut s = base_sig();
        assert_eq!(resolve_mood(s, 10.0, 0.5, false, SongVibe::ChillGroove, 0.0, false, MusicPhase::Normal, 0.3, PartyStyle::Edm, true, false, false, false), Mood::Idle);
        assert_eq!(resolve_mood(s, 200.0, 0.5, false, SongVibe::ChillGroove, 0.0, false, MusicPhase::Normal, 0.3, PartyStyle::Edm, true, false, false, false), Mood::Sleep);
        assert_eq!(resolve_mood(s, 400.0, 0.5, false, SongVibe::ChillGroove, 0.0, false, MusicPhase::Normal, 0.3, PartyStyle::Edm, true, false, false, false), Mood::DeepSleep);

        s.playing = true;
        // Context-locked SadBallad NEVER jumps to EDM/Disco even on a loud chorus!
        assert_eq!(resolve_mood(s, 0.0, 0.5, false, SongVibe::SadBallad, -3.2, false, MusicPhase::Climax, 0.22, PartyStyle::Disco, true, false, false, false), Mood::Sad);
        assert_eq!(resolve_mood(s, 0.0, 0.5, false, SongVibe::SadBallad, -2.0, false, MusicPhase::Normal, 0.40, PartyStyle::Edm, true, false, false, false), Mood::Chill);

        // Disco tracks enter Mood::Disco IMMEDIATELY even with Spatial/AI Sound permanently enabled!
        s.spatial_or_ai = true;
        assert_eq!(resolve_mood(s, 0.0, 0.5, false, SongVibe::UpbeatParty, 2.8, true, MusicPhase::Normal, 0.25, PartyStyle::Disco, true, false, false, false), Mood::Disco);
        // And when Spatial/AI Sound is freshly toggled ON (`spatial_boost_active = true`), celebrates with Mood::Spatial!
        assert_eq!(resolve_mood(s, 0.0, 0.5, false, SongVibe::UpbeatParty, 2.8, true, MusicPhase::Normal, 0.25, PartyStyle::Disco, true, false, false, true), Mood::Spatial);
        s.spatial_or_ai = false;

        // UpbeatParty NEVER turns Sad on a soft intro/breakdown, and fires EDM/DJ/Disco on climax!
        assert_eq!(resolve_mood(s, 0.0, 0.5, false, SongVibe::UpbeatParty, 3.0, false, MusicPhase::Soft, 0.30, PartyStyle::Edm, true, false, false, false), Mood::Chill);
        assert_eq!(resolve_mood(s, 0.0, 0.5, false, SongVibe::UpbeatParty, 3.0, false, MusicPhase::Climax, 0.70, PartyStyle::Edm, true, false, false, false), Mood::Edm);
        assert_eq!(resolve_mood(s, 0.0, 0.5, false, SongVibe::UpbeatParty, 3.0, false, MusicPhase::Climax, 0.70, PartyStyle::Dj, true, false, false, false), Mood::Dj);
        assert_eq!(resolve_mood(s, 0.0, 0.5, false, SongVibe::UpbeatParty, 3.0, true, MusicPhase::Climax, 0.70, PartyStyle::Disco, true, false, false, false), Mood::Disco);

        // ChillGroove: Soft -> Sad (low danceability), Normal -> Chill, percussive Climax -> Edm/Dj/Disco
        assert_eq!(resolve_mood(s, 0.0, 0.5, false, SongVibe::ChillGroove, 0.0, false, MusicPhase::Normal, 0.35, PartyStyle::Edm, true, false, false, false), Mood::Chill);
        assert_eq!(resolve_mood(s, 0.0, 0.5, false, SongVibe::ChillGroove, 0.0, false, MusicPhase::Soft, 0.20, PartyStyle::Edm, true, false, false, false), Mood::Sad);
        assert_eq!(resolve_mood(s, 0.0, 0.5, false, SongVibe::ChillGroove, 0.0, false, MusicPhase::Climax, 0.62, PartyStyle::Edm, true, false, false, false), Mood::Edm);
        assert_eq!(resolve_mood(s, 0.0, 0.5, false, SongVibe::ChillGroove, 0.0, false, MusicPhase::Climax, 0.62, PartyStyle::Dj, true, false, false, false), Mood::Dj);
        assert_eq!(resolve_mood(s, 0.0, 0.5, false, SongVibe::ChillGroove, 0.0, false, MusicPhase::Climax, 0.62, PartyStyle::Disco, true, false, false, false), Mood::Disco);

        // Volume threshold: Max >= 70% (low volume / mute stays in normal song mood)
        assert_eq!(resolve_mood(s, 0.0, 0.10, false, SongVibe::UpbeatParty, 3.0, false, MusicPhase::Climax, 0.8, PartyStyle::Edm, true, false, false, false), Mood::Edm);
        assert_eq!(resolve_mood(s, 0.0, 0.50, true, SongVibe::UpbeatParty, 3.0, false, MusicPhase::Climax, 0.8, PartyStyle::Edm, true, false, false, false), Mood::Edm);
        assert_eq!(resolve_mood(s, 0.0, 0.70, false, SongVibe::ChillGroove, 0.0, false, MusicPhase::Normal, 0.3, PartyStyle::Edm, true, false, false, false), Mood::MaxVol);

        assert_eq!(resolve_mood(s, 0.0, 0.5, false, SongVibe::ChillGroove, 0.0, false, MusicPhase::Normal, 0.3, PartyStyle::Edm, true, true, false, false), Mood::Love);
        assert_eq!(resolve_mood(s, 0.0, 0.5, false, SongVibe::ChillGroove, 0.0, false, MusicPhase::Normal, 0.3, PartyStyle::Edm, true, false, true, false), Mood::Dj);

        // Lyrics open dynamically mixes Karaoke (`Mood::Lyrics`) with live music moods & Spatial!
        s.spatial_or_ai = true;
        s.lyrics_open = true;
        assert_eq!(resolve_mood(s, 0.0, 0.5, false, SongVibe::ChillGroove, 0.0, false, MusicPhase::Normal, 0.3, PartyStyle::Edm, true, false, false, false), Mood::Lyrics);
        assert_eq!(resolve_mood(s, 0.0, 0.5, false, SongVibe::ChillGroove, 0.0, false, MusicPhase::Normal, 0.3, PartyStyle::Edm, false, false, false, false), Mood::Spatial);
        // Even with Lyrics open, a song climax reacts immediately to the music (EDM/Disco) instead of freezing in Karaoke!
        s.spatial_or_ai = false;
        assert_eq!(resolve_mood(s, 0.0, 0.5, false, SongVibe::UpbeatParty, 3.0, true, MusicPhase::Climax, 0.7, PartyStyle::Disco, true, false, false, false), Mood::Disco);
        assert_eq!(resolve_mood(s, 0.0, 0.5, false, SongVibe::SadBallad, -3.0, false, MusicPhase::Soft, 0.2, PartyStyle::Edm, false, false, false, false), Mood::Sad);

        // Search typing & Shazam both map to Searching (`Mood::Shazam`)
        s.buffering = true;
        assert_eq!(resolve_mood(s, 0.0, 0.5, false, SongVibe::ChillGroove, 0.0, false, MusicPhase::Normal, 0.3, PartyStyle::Edm, true, false, false, false), Mood::Loading);
        s.searching = true;
        assert_eq!(resolve_mood(s, 0.0, 0.5, false, SongVibe::ChillGroove, 0.0, false, MusicPhase::Normal, 0.3, PartyStyle::Edm, true, false, false, false), Mood::Shazam);
        s.searching = false;
        s.shazam_listening = true;
        assert_eq!(resolve_mood(s, 0.0, 0.5, false, SongVibe::ChillGroove, 0.0, false, MusicPhase::Normal, 0.3, PartyStyle::Edm, true, false, false, false), Mood::Shazam);
        s.offline = true;
        assert_eq!(resolve_mood(s, 0.0, 0.5, false, SongVibe::ChillGroove, 0.0, false, MusicPhase::Normal, 0.3, PartyStyle::Edm, true, false, false, false), Mood::Offline);
    }

    #[test]
    fn song_vibe_analyzer_and_zero_repeat_shuffle_bag_work_accurately() {
        let (sad_vibe, _, sad_disco, _) = analyze_song_vibe("Cơn Mưa Cô Đơn (Acoustic Piano)", "Vũ.", "Ballad Đêm", None, None);
        assert_eq!(sad_vibe, SongVibe::SadBallad);
        assert!(!sad_disco);

        let (party_vibe, _, _, _) = analyze_song_vibe("Night Club (Vinahouse Remix)", "DJ Neon", "Festival", None, None);
        assert_eq!(party_vibe, SongVibe::UpbeatParty);

        // Iconic Disco track WITHOUT literal "disco" in title still triggers Disco!
        let (disco_vibe, _, is_disco, pref) = analyze_song_vibe("Levitating", "Dua Lipa", "Future Nostalgia", None, None);
        assert_eq!(disco_vibe, SongVibe::UpbeatParty);
        assert!(is_disco);
        assert_eq!(pref, PartyStyle::Disco);

        // Unknown title with Apple Music Genre = "Disco" & Deezer BPM = 120 -> guaranteed Disco!
        let intel = TrackIntel { genre: "Disco".into(), bpm: 120.0, gain: -7.5 };
        let (cloud_vibe, _, cloud_disco, cloud_pref) = analyze_song_vibe("Untitled Groove", "Unknown Band", "", None, Some(&intel));
        assert_eq!(cloud_vibe, SongVibe::UpbeatParty);
        assert!(cloud_disco);
        assert_eq!(cloud_pref, PartyStyle::Disco);

        // Unknown title with Apple Music Genre = "Singer/Songwriter" & slow BPM = 74 -> SadBallad!
        let slow_intel = TrackIntel { genre: "Singer/Songwriter".into(), bpm: 74.0, gain: -12.0 };
        let (slow_vibe, _, slow_disco, _) = analyze_song_vibe("Quiet Night", "New Singer", "", None, Some(&slow_intel));
        assert_eq!(slow_vibe, SongVibe::SadBallad);
        assert!(!slow_disco);

        // Shuffle-bag must return all 10 unique lines in a mood bank with ZERO repeats before reshuffling!
        let mut st = MascotState::default();
        let bank = mood_speech_lines(Mood::Disco);
        let mut seen = std::collections::HashSet::new();
        for _ in 0..bank.len() {
            let line = st.pick_unique("m-disco", bank);
            assert!(seen.insert(line), "Shuffle-bag repeated a line before exhausting the bank!");
        }
        assert_eq!(seen.len(), bank.len());
    }

    #[test]
    fn rapid_skips_trigger_grumpy_and_interaction_wakes_sleeping_mochi() {
        let mut st = MascotState::default();
        st.last_now = 1.0;
        st.on_skip();
        assert!(st.active_action.is_none());
        st.last_now = 2.0;
        st.on_skip();
        assert!(st.active_action.is_none());
        st.last_now = 3.0;
        st.on_skip();
        assert!(matches!(st.active_action, Some((CuteAction::Grumpy, _))));
        assert!(st.speech_until > 3.0);

        // Put Mochi into Sleep, then interact -> must wake back to Idle immediately.
        let mut s = base_sig();
        st.paused_since = Some(0.0);
        st.tick(s, 220.0);
        assert_eq!(st.mood, Mood::Sleep);
        s.user_interacted = true;
        st.tick(s, 221.0);
        assert_eq!(st.mood, Mood::Idle);
    }

    #[test]
    fn mochi_cat_renders_all_moods_and_actions_without_panics() {
        let ctx = egui::Context::default();
        let mut st = MascotState::default();
        // Keep test deterministic on headless CI runners where CoreAudio volume may be muted/0%.
        st.sys_vol_checked_at = 999.0;
        st.sys_vol = 0.5;
        st.sys_muted = false;
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 800.0));
        let mut sig = base_sig();
        sig.playing = true;
        for (i, &act) in [
            CuteAction::Pet,
            CuteAction::Knead,
            CuteAction::Wash,
            CuteAction::Stretch,
            CuteAction::EarTwitch,
            CuteAction::Grumpy,
            CuteAction::Pounce,
            CuteAction::Starstruck,
            CuteAction::LeftPaw,
            CuteAction::RightPaw,
            CuteAction::BothPaws,
            CuteAction::SparkleEyes,
            CuteAction::Lightstick,
            CuteAction::PushCup,
            CuteAction::PuffUp,
            CuteAction::HeartEyes,
            CuteAction::CardboardBox,
            CuteAction::YarnBall,
            CuteAction::ToiletPaper,
            CuteAction::WaterfallCry,
            CuteAction::EatPizza,
            CuteAction::ChristmasTree,
            CuteAction::CozyScarf,
            CuteAction::HoldKnife,
            CuteAction::RainUmbrella,
            CuteAction::Confused,
            CuteAction::LowBattery,
            CuteAction::SoulBurn,
            CuteAction::SickBlanket,
            CuteAction::BubbleBath,
            CuteAction::ToiletTime,
            CuteAction::Fishbowl,
            CuteAction::PlayGuitar,
            CuteAction::PlayPiano,
            CuteAction::PlayDrums,
            CuteAction::PlayTrumpet,
        ]
        .iter()
        .enumerate()
        {
            st.trigger_action(act, i as f64 + 1.0, false);
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                paint_on_toolbar(&mut st, ui, pos2(1050.0, 720.0), screen, sig, i as f64 + 1.2);
            });
            out.textures_delta.clear();
        }
        // Verify all 7 cat-coat fur skins round-trip their keys and render cleanly on toolbar & Mini View scales.
        for (i, &skin) in FurSkin::ALL.iter().enumerate() {
            assert_eq!(FurSkin::from_key(skin.key()), skin);
            st.fur_skin = skin;
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                paint_on_toolbar(&mut st, ui, pos2(1050.0, 720.0), screen, sig, 60.0 + i as f64 * 0.5);
                paint_on_toolbar_scaled(&mut st, ui, pos2(300.0, 200.0), screen, sig, 60.0 + i as f64 * 0.5, 0.65);
            });
            out.textures_delta.clear();
        }
        st.fur_skin = FurSkin::Black;
        // Explicitly render Mood::Disco (disco ball + beams + sunglasses + alternating boogie paws).
        st.active_action = None;
        st.mood = Mood::Disco;
        st.track_vibe = SongVibe::UpbeatParty;
        st.track_disco_affinity = true;
        st.party_style = PartyStyle::Disco;
        st.danceability = 0.72;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            paint_on_toolbar(&mut st, ui, pos2(1050.0, 720.0), screen, sig, 20.5);
        });
        out.textures_delta.clear();

        // Explicitly render Mood::Dj (upgraded Image-1 paw-print vinyl turntable deck + scratching paws).
        st.active_action = None;
        st.mood = Mood::Dj;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            paint_on_toolbar(&mut st, ui, pos2(1050.0, 720.0), screen, sig, 21.0);
        });
        out.textures_delta.clear();

        // Explicitly render Mood::Lyrics Karaoke across all 6 vocal expression phrases
        // (spotlight cone + glowing mesh mic + acoustic rings + gripping paw + eye/mouth cycle).
        sig.lyrics_open = true;
        st.mood = Mood::Lyrics;
        for step in 0..6 {
            st.beat_phase = step as f64 * 1.5 + 0.25;
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                paint_on_toolbar(&mut st, ui, pos2(1050.0, 720.0), screen, sig, 22.0 + step as f64 * 0.6);
            });
            out.textures_delta.clear();
        }
        assert!(st.rig.alpha_karaoke > 0.3, "expected karaoke rig alpha to fade in, got {}", st.rig.alpha_karaoke);
    }

    #[test]
    fn beat_phase_is_continuous_and_rig_crossfades_smoothly() {
        let mut st = MascotState::default();
        let mut sig = base_sig();
        sig.playing = true;
        st.tick(sig, 100.0);
        let p0 = st.beat_phase;
        // Sudden BPM shift mid-song must NEVER cause a phase jump/teleport!
        st.beat_sec = 0.42;
        st.tick(sig, 100.016);
        let dp = st.beat_phase - p0;
        assert!(dp > 0.0 && dp < 0.08, "expected smooth monotonic phase delta, got {dp}");

        // Switching Idle -> Disco must smoothly interpolate rig alpha & pose instead of teleporting!
        let idle_pose = compute_pose(&st, 100.016);
        st.rig.step(&idle_pose, mood_spec(Mood::Idle), 0.016);
        assert_eq!(st.rig.alpha_disco, 0.0);

        st.mood = Mood::Disco;
        let disco_pose = compute_pose(&st, 100.032);
        st.rig.step(&disco_pose, mood_spec(Mood::Disco), 0.016);
        assert!(
            st.rig.alpha_disco > 0.05 && st.rig.alpha_disco < 0.45,
            "disco alpha should fade in smoothly, got {}",
            st.rig.alpha_disco
        );
        assert!(st.rig.settling);
    }

    #[test]
    fn articulated_ears_and_cat_cursor_tail_capsule_work_cleanly() {
        let mut st = MascotState::default();
        let sig = base_sig();
        st.tick(sig, 10.0);

        // 1. 12-bone MochiSkeleton must preserve Mochi's exact authentic rest silhouette (identity at rest).
        let (rest_body, _, _) = deformed_cat_body(0.0, 0.0);
        let rest_skel = MochiSkeleton::from_rig(&SmoothedRig::default());
        let max_rest_err = rest_body
            .iter()
            .map(|&p| {
                let s = rest_skel.skin_body_point(p);
                (s[0] - p[0]).hypot(s[1] - p[1])
            })
            .fold(0.0f32, f32::max);
        assert!(max_rest_err < 1e-4, "skeleton skinning at rest must be exact identity, got err={max_rest_err}");

        // 2. EarTwitch & spine flex must deform Mochi's skinned body contour smoothly via LBS bones!
        st.trigger_action(CuteAction::EarTwitch, 10.0, false);
        for k in 1..=20 {
            let pose = compute_pose(&st, 10.0 + k as f64 * 0.02);
            st.rig.step_with_gaze(&pose, mood_spec(Mood::Idle), 0.02, 0.3, 0.0, 0.0, 0.0, 0.0);
        }
        let ear_l = st.rig.ear_l.val;
        let ear_r = st.rig.ear_r.val;
        assert!(ear_l.abs() > 2.0 || ear_r.abs() > 2.0, "expected ears to deflect during EarTwitch, got L={ear_l}, R={ear_r}");
        let posed_skel = MochiSkeleton::from_rig(&st.rig);
        let max_delta = rest_body
            .iter()
            .map(|&p| {
                let s = posed_skel.skin_body_point(p);
                (s[0] - p[0]).hypot(s[1] - p[1])
            })
            .fold(0.0f32, f32::max);
        assert!(max_delta > 0.8, "expected 12-bone LBS silhouette to deform smoothly, max_delta={max_delta}");

        // 3. Sitting Cat Cursor chubby curved FK tail: plump taper, > 45 deg curve, traveling-wave lag.
        st.active_action = None;
        let mut pose = compute_pose(&st, 12.0);
        pose.tail_wave_amp = 16.0;
        pose.tail_wave_phase = 1.2;
        for _ in 0..25 {
            st.rig.step_with_gaze(&pose, mood_spec(Mood::Idle), 0.016, 0.0, 0.0, 0.0, 0.0, 0.0);
        }
        let spread = (st.rig.tail_ang[0].val - st.rig.tail_ang[3].val).abs();
        assert!(spread > 3.0, "expected traveling S-wave lag between tail base and tip, spread={spread}");
        let tail_skel = MochiSkeleton::from_rig(&st.rig);
        let geom = build_tail_geometry_from_joints(&tail_skel.tail_joints);
        let r0 = geom.samples.first().unwrap().r;
        let r1 = geom.samples.last().unwrap().r;
        assert!(r1 > r0 && r1 >= 12.0, "tail should flare smoothly into a plush bulbous tip, got r0={r0}, r1={r1}");
        let tip_y = geom.samples.last().unwrap().c[1];
        assert!((175.0..=230.0).contains(&tip_y), "shorter chubby tail tip should balance Mochi's body, got tip_y={tip_y}");
        let base_dir = [
            geom.samples[1].c[0] - geom.samples[0].c[0],
            geom.samples[1].c[1] - geom.samples[0].c[1],
        ];
        let b_len = base_dir[0].hypot(base_dir[1]).max(1e-4);
        let dot = ((base_dir[0] / b_len) * geom.tip_dir[0] + (base_dir[1] / b_len) * geom.tip_dir[1]).clamp(-1.0, 1.0);
        assert!(dot.acos().to_degrees() > 45.0, "sitting tail should have a natural curved arc");

        // 4. Cat Cursor physical blink engine: fast snap-close, left/right micro-stagger, elastic reopen & slow blink!
        let mut bp = BlinkPhysics::default();
        bp.trigger(BlinkKind::Single, 5.0, 0.016);
        let mut fixed_rand = || 0.5f32;
        let mut peak_close = 0.0f32;
        let mut max_lr_diff = 0.0f32;
        for step in 1..=20 {
            bp.step(5.0 + step as f64 * 0.016, 0.016, true, true, false, 0.0, 0.0, &mut fixed_rand);
            peak_close = peak_close.max(bp.lid_l.val);
            max_lr_diff = max_lr_diff.max((bp.lid_l.val - bp.lid_r.val).abs());
        }
        assert!(peak_close > 0.85, "single blink should close eyelids cleanly, peak={peak_close}");
        assert!(max_lr_diff > 0.05, "left/right eyelids should have natural micro-stagger, diff={max_lr_diff}");
        assert!(bp.lid_l.val < 0.25, "eyelid should reopen smoothly after single blink, got {}", bp.lid_l.val);

        // 5. Verify Cat Cursor Sleep `z z z`, un-squashed upright sleep pose, bone overlay, and crisp white bubble.
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 800.0));
        st.show_bones = true;
        st.paused_since = Some(0.0);
        st.speech_text = "Khò khò... ngủ ngon nhé~".to_owned();
        st.speech_until = 250.0;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            paint_on_toolbar(&mut st, ui, pos2(1050.0, 720.0), screen, sig, 220.0);
        });
        out.textures_delta.clear();
        assert_eq!(st.mood, Mood::Sleep);
        let sleep_pose = compute_pose(&st, 220.0);
        assert!(
            sleep_pose.scale_x <= 1.04 && sleep_pose.scale_y >= 0.96,
            "sleep pose should keep upright body without squashing, got sx={}, sy={}",
            sleep_pose.scale_x,
            sleep_pose.scale_y
        );
        st.mood = Mood::DeepSleep;
        let deep_pose = compute_pose(&st, 420.0);
        assert!(
            deep_pose.scale_x <= 1.04 && deep_pose.scale_y >= 0.96,
            "deep sleep pose should keep upright body without squashing, got sx={}, sy={}",
            deep_pose.scale_x,
            deep_pose.scale_y
        );
        assert!(st.bubble_spring.val > 0.0, "speech bubble spring should animate open");

        // 6. Petting Mochi spawns "MEOW!" (never "prrr~") + 2–3 randomized big/small hearts.
        st.particles.clear();
        st.trigger_action(CuteAction::Pet, 300.0, false);
        assert!(st.particles.iter().any(|p| p.text == "MEOW!"), "petting Mochi should spawn MEOW!");
        assert!(!st.particles.iter().any(|p| p.text == "prrr~"), "petting Mochi must not spawn prrr~");
        let pet_hearts: Vec<f32> = st
            .particles
            .iter()
            .filter(|p| p.text == "♥" || p.text == "♡")
            .map(|p| p.size_px)
            .collect();
        assert!(
            (2..=3).contains(&pet_hearts.len()),
            "petting Mochi should spawn 2..=3 hearts, got {}",
            pet_hearts.len()
        );

        // 7. Verify all 15 EyeColor presets (14 static incl. 3 heterochromia + FollowSong) round-trip cleanly via key() / from_key() and resolve song accent.
        assert_eq!(EyeColor::ALL.len(), 15);
        assert_eq!(EyeColor::STATIC_SWATCHES.len(), 14);
        for ec in EyeColor::ALL {
            assert_eq!(EyeColor::from_key(ec.key()), ec);
            let _ = ec.colors();
        }
        for odd in [EyeColor::OddEye, EyeColor::OddPinkCyan, EyeColor::OddEmeraldAmber] {
            let ((l, _), (r, _)) = odd.colors();
            assert_ne!(l, r, "heterochromia preset {odd:?} must have distinct left/right iris colors");
        }
        let song_col = Color32::from_rgb(240, 88, 132);
        let ((fi_l, fg_l), (fi_r, fg_r)) = EyeColor::FollowSong.resolve_colors(Some(song_col));
        assert_eq!(fg_l, song_col);
        assert_eq!(fg_r, song_col);
        assert_eq!(fi_l, fi_r);
        assert_eq!(EyeColor::Gold.next(), EyeColor::White);
        assert_eq!(EyeColor::OddEye.next(), EyeColor::Ruby);
        assert_eq!(EyeColor::Silver.next(), EyeColor::OddPinkCyan);
        assert_eq!(EyeColor::OddPinkCyan.next(), EyeColor::OddEmeraldAmber);
        assert_eq!(EyeColor::OddEmeraldAmber.next(), EyeColor::FollowSong);
        assert_eq!(EyeColor::FollowSong.next(), EyeColor::Gold);
    }

    #[test]
    fn appearance_picker_places_beside_mochi_without_overlap() {
        // 1. Main Window: Mochi perched on right side of dock -> full-size popup to the LEFT, >=14pt gap.
        let main_screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0));
        let main_hit = Rect::from_min_max(pos2(970.0, 682.0), pos2(1032.0, 730.0));
        let (pos, align, compact) = appearance_picker_placement(main_hit, main_screen);
        assert!(!compact, "Main window should use full-size appearance picker");
        assert_eq!(align, egui::Align2::RIGHT_BOTTOM);
        assert!(pos.x <= main_hit.left() - 14.0 + 0.01, "Popup right edge must stay clear of Mochi's left flank");

        // 2. Mini View Pill (414×158), centered Mochi -> compact popup to the LEFT, vertically centered, >=8pt gap.
        let pill_screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(414.0, 158.0));
        let pill_hit = Rect::from_min_max(pos2(187.0, 53.0), pos2(227.0, 84.0));
        let (pos, align, compact) = appearance_picker_placement(pill_hit, pill_screen);
        assert!(compact, "Mini View Pill must use compact picker so it fits inside 158pt height");
        assert_eq!(align, egui::Align2::RIGHT_CENTER);
        assert!(pos.x <= pill_hit.left() - 8.0 + 0.01);
        assert!((pos.y - pill_screen.center().y).abs() < 0.01);

        // 3. Mini View Pill, left-aligned Mochi -> compact popup flips cleanly to the RIGHT of Mochi!
        let pill_left_hit = Rect::from_min_max(pos2(112.0, 53.0), pos2(152.0, 84.0));
        let (pos, align, compact) = appearance_picker_placement(pill_left_hit, pill_screen);
        assert!(compact);
        assert_eq!(align, egui::Align2::LEFT_CENTER);
        assert!(pos.x >= pill_left_hit.right() + 8.0 - 0.01);
    }

    #[test]
    fn multi_click_combo_and_context_music_mapping_work_accurately() {
        let mut st = MascotState::default();
        // Rapid click streak: 1=Pet, 2=SparkleEyes, 3=HeartEyes, 4+=PuffUp
        assert_eq!(st.on_click(10.0), CuteAction::Pet);
        assert_eq!(st.on_click(10.6), CuteAction::SparkleEyes);
        assert_eq!(st.on_click(11.2), CuteAction::HeartEyes);
        assert_eq!(st.on_click(11.8), CuteAction::PuffUp);
        assert_eq!(st.on_click(12.3), CuteAction::PuffUp);
        // After combo window expires (>2.4s), resets cleanly back to 1=Pet!
        assert_eq!(st.on_click(16.0), CuteAction::Pet);

        // Rain track detection -> RainUmbrella
        assert!(detect_rain_track("Cơn Mưa Ngang Qua", "", None));
        assert!(detect_rain_track("Singing in the Rain", "", None));
        assert!(!detect_rain_track("Nắng Ấm Xa Dần", "", None));

        st.sync_track_context(101, "Cơn Mưa Cô Đơn", "Vũ.", "", None, false, 20.0);
        assert!(st.track_is_rainy);
        assert_eq!(st.pick_music_context_action(), Some(CuteAction::RainUmbrella));

        // Ultra-sad non-rain track -> WaterfallCry
        st.sync_track_context(102, "Chia Tay Đau Lòng", "Singer", "Cô Đơn", None, false, 25.0);
        st.mood = Mood::Sad;
        st.track_vibe = SongVibe::SadBallad;
        st.track_vibe_score = -3.4;
        assert!(!st.track_is_rainy);
        assert_eq!(st.pick_music_context_action(), Some(CuteAction::WaterfallCry));

        // Upbeat/energetic pop/party track -> Lightstick
        st.sync_track_context(103, "Dance Tonight (Party)", "Pop Star", "Hits", None, false, 30.0);
        st.mood = Mood::Edm;
        st.danceability = 0.72;
        st.smooth_bass = 0.25;
        assert!(!st.track_is_rainy);
        assert_eq!(st.pick_music_context_action(), Some(CuteAction::Lightstick));

        // Calm/normal track with silent audio -> None (no forced prop without energy)
        st.sync_track_context(104, "Afternoon Breeze", "Unknown Artist", "Calm", None, false, 35.0);
        st.mood = Mood::Chill;
        st.track_vibe = SongVibe::ChillGroove;
        st.track_vibe_score = 0.0;
        st.danceability = 0.30;
        st.smooth_energy = 0.0;
        assert_eq!(st.pick_music_context_action(), None);

        // Musical instrument detection & automatic context mapping (DJ, Guitar, Piano, Drums, Trumpet)
        assert_eq!(detect_track_instrument("Bohemian Rhapsody", "Queen", "Rock Classics", None), TrackInstrument::Guitar);
        assert_eq!(detect_track_instrument("River Flows In You", "Yiruma", "Piano Solo", None), TrackInstrument::Piano);
        assert_eq!(detect_track_instrument("Lối Nhỏ", "Đen Vâu", "Rap Việt", None), TrackInstrument::Drums);
        assert_eq!(detect_track_instrument("Autumn Leaves", "Chet Baker", "Smooth Jazz Trumpet", None), TrackInstrument::Trumpet);
        assert_eq!(detect_track_instrument("Faded (Vinahouse Remix)", "DJ Masew", "Club", None), TrackInstrument::Dj);

        st.sync_track_context(201, "Sweet Child O' Mine", "Rock Band", "Guitar Legends", None, false, 40.0);
        assert_eq!(st.pick_music_context_action(), Some(CuteAction::PlayGuitar));

        st.sync_track_context(202, "Kiss The Rain (Instrumental)", "Yiruma", "Piano", None, false, 45.0);
        // "Rain" in title takes rain-umbrella priority, whereas pure piano title triggers PlayPiano!
        assert_eq!(st.pick_music_context_action(), Some(CuteAction::RainUmbrella));
        st.sync_track_context(203, "River Flows In You", "Yiruma", "Piano", None, false, 46.0);
        assert_eq!(st.pick_music_context_action(), Some(CuteAction::PlayPiano));

        st.sync_track_context(204, "Drum & Bass Anthem", "MC Beat", "Trap", None, false, 50.0);
        assert_eq!(st.pick_music_context_action(), Some(CuteAction::PlayDrums));

        st.sync_track_context(205, "Midnight Jazz Saxophone", "Chet Baker", "Brass", None, false, 55.0);
        assert_eq!(st.pick_music_context_action(), Some(CuteAction::PlayTrumpet));

        // Idle randomizer must NEVER emit music-locked actions (Lightstick, WaterfallCry, RainUmbrella, Instruments)
        for _ in 0..80 {
            let act = st.pick_idle_action();
            assert!(
                !matches!(
                    act,
                    CuteAction::Lightstick
                        | CuteAction::WaterfallCry
                        | CuteAction::RainUmbrella
                        | CuteAction::PlayGuitar
                        | CuteAction::PlayPiano
                        | CuteAction::PlayDrums
                        | CuteAction::PlayTrumpet
                ),
                "idle randomizer leaked music-locked action: {act:?}"
            );
        }
    }

    /// Software-rasterize egui's tessellated meshes into a crisp transparent `size x size` RGBA PNG.
    fn rasterize_egui_primitives(
        primitives: &[egui::ClippedPrimitive],
        textures: &HashMap<egui::TextureId, (usize, usize, Vec<[f32; 4]>)>,
        size: u32,
        ppp: f32,
    ) -> image::RgbaImage {
        let w = size as usize;
        let h = size as usize;
        // Premultiplied float RGBA framebuffer for exact smooth halo & anti-aliased edge compositing.
        let mut fb = vec![[0.0f32; 4]; w * h];

        for cp in primitives {
            let egui::epaint::Primitive::Mesh(mesh) = &cp.primitive else { continue };
            let tex = textures.get(&mesh.texture_id);
            let clip_min_x = (cp.clip_rect.min.x * ppp).floor().max(0.0) as i32;
            let clip_min_y = (cp.clip_rect.min.y * ppp).floor().max(0.0) as i32;
            let clip_max_x = (cp.clip_rect.max.x * ppp).ceil().min(w as f32) as i32;
            let clip_max_y = (cp.clip_rect.max.y * ppp).ceil().min(h as f32) as i32;

            for tri in mesh.indices.chunks_exact(3) {
                let v0 = mesh.vertices[tri[0] as usize];
                let v1 = mesh.vertices[tri[1] as usize];
                let v2 = mesh.vertices[tri[2] as usize];
                let (x0, y0) = (v0.pos.x * ppp, v0.pos.y * ppp);
                let (x1, y1) = (v1.pos.x * ppp, v1.pos.y * ppp);
                let (x2, y2) = (v2.pos.x * ppp, v2.pos.y * ppp);
                let area = (x1 - x0) * (y2 - y0) - (y1 - y0) * (x2 - x0);
                if area.abs() < 1e-6 {
                    continue;
                }
                let inv_area = 1.0 / area;
                let min_x = x0.min(x1).min(x2).floor().max(clip_min_x as f32) as i32;
                let max_x = x0.max(x1).max(x2).ceil().min((clip_max_x - 1) as f32) as i32;
                let min_y = y0.min(y1).min(y2).floor().max(clip_min_y as f32) as i32;
                let max_y = y0.max(y1).max(y2).ceil().min((clip_max_y - 1) as f32) as i32;
                if min_x > max_x || min_y > max_y {
                    continue;
                }
                let c0 = [
                    v0.color.r() as f32 / 255.0,
                    v0.color.g() as f32 / 255.0,
                    v0.color.b() as f32 / 255.0,
                    v0.color.a() as f32 / 255.0,
                ];
                let c1 = [
                    v1.color.r() as f32 / 255.0,
                    v1.color.g() as f32 / 255.0,
                    v1.color.b() as f32 / 255.0,
                    v1.color.a() as f32 / 255.0,
                ];
                let c2 = [
                    v2.color.r() as f32 / 255.0,
                    v2.color.g() as f32 / 255.0,
                    v2.color.b() as f32 / 255.0,
                    v2.color.a() as f32 / 255.0,
                ];

                for py in min_y..=max_y {
                    let y = py as f32 + 0.5;
                    let row_off = py as usize * w;
                    for px in min_x..=max_x {
                        let x = px as f32 + 0.5;
                        let w0 = ((x1 - x) * (y2 - y) - (y1 - y) * (x2 - x)) * inv_area;
                        let w1 = ((x2 - x) * (y0 - y) - (y2 - y) * (x0 - x)) * inv_area;
                        let w2 = 1.0 - w0 - w1;
                        if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                            continue;
                        }
                        let mut sr = w0 * c0[0] + w1 * c1[0] + w2 * c2[0];
                        let mut sg = w0 * c0[1] + w1 * c1[1] + w2 * c2[1];
                        let mut sb = w0 * c0[2] + w1 * c1[2] + w2 * c2[2];
                        let mut sa = w0 * c0[3] + w1 * c1[3] + w2 * c2[3];

                        if let Some((tw, th, tdata)) = tex {
                            let u = (w0 * v0.uv.x + w1 * v1.uv.x + w2 * v2.uv.x).clamp(0.0, 1.0);
                            let v = (w0 * v0.uv.y + w1 * v1.uv.y + w2 * v2.uv.y).clamp(0.0, 1.0);
                            let fx = u * (*tw as f32 - 1.0);
                            let fy = v * (*th as f32 - 1.0);
                            let ix0 = (fx.floor() as usize).min(tw - 1);
                            let iy0 = (fy.floor() as usize).min(th - 1);
                            let ix1 = (ix0 + 1).min(tw - 1);
                            let iy1 = (iy0 + 1).min(th - 1);
                            let tx = fx - ix0 as f32;
                            let ty = fy - iy0 as f32;
                            let s00 = tdata[iy0 * *tw + ix0];
                            let s10 = tdata[iy0 * *tw + ix1];
                            let s01 = tdata[iy1 * *tw + ix0];
                            let s11 = tdata[iy1 * *tw + ix1];
                            let tr = (s00[0] * (1.0 - tx) + s10[0] * tx) * (1.0 - ty)
                                + (s01[0] * (1.0 - tx) + s11[0] * tx) * ty;
                            let tg = (s00[1] * (1.0 - tx) + s10[1] * tx) * (1.0 - ty)
                                + (s01[1] * (1.0 - tx) + s11[1] * tx) * ty;
                            let tb = (s00[2] * (1.0 - tx) + s10[2] * tx) * (1.0 - ty)
                                + (s01[2] * (1.0 - tx) + s11[2] * tx) * ty;
                            let ta = (s00[3] * (1.0 - tx) + s10[3] * tx) * (1.0 - ty)
                                + (s01[3] * (1.0 - tx) + s11[3] * tx) * ty;
                            sr *= tr;
                            sg *= tg;
                            sb *= tb;
                            sa *= ta;
                        }
                        if sa <= 1e-4 {
                            continue;
                        }
                        let dst = &mut fb[row_off + px as usize];
                        let inv = 1.0 - sa.clamp(0.0, 1.0);
                        dst[0] = sr + dst[0] * inv;
                        dst[1] = sg + dst[1] * inv;
                        dst[2] = sb + dst[2] * inv;
                        dst[3] = sa + dst[3] * inv;
                    }
                }
            }
        }

        let mut img = image::RgbaImage::new(size, size);
        for y in 0..h {
            for x in 0..w {
                let p = fb[y * w + x];
                let a = p[3].clamp(0.0, 1.0);
                if a <= 1e-4 {
                    img.put_pixel(x as u32, y as u32, image::Rgba([0, 0, 0, 0]));
                } else {
                    let r = ((p[0] / a).clamp(0.0, 1.0) * 255.0).round() as u8;
                    let g = ((p[1] / a).clamp(0.0, 1.0) * 255.0).round() as u8;
                    let b = ((p[2] / a).clamp(0.0, 1.0) * 255.0).round() as u8;
                    let au = (a * 255.0).round() as u8;
                    img.put_pixel(x as u32, y as u32, image::Rgba([r, g, b, au]));
                }
            }
        }
        img
    }

    #[test]
    #[ignore]
    fn export_all_mochi_branding_1000px() {
        let out_root = std::path::PathBuf::from("/Users/datnguyen/Desktop/ytm-rs-custom/mochi-branding");
        let moods_dir = out_root.join("moods");
        let actions_dir = out_root.join("actions");
        let _ = std::fs::remove_dir_all(&moods_dir);
        let _ = std::fs::remove_dir_all(&actions_dir);
        std::fs::create_dir_all(&moods_dir).unwrap();
        std::fs::create_dir_all(&actions_dir).unwrap();

        let size_px = 1000u32;
        let canvas_pt = 112.0f32;
        let ppp = size_px as f32 / canvas_pt;
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(canvas_pt, canvas_pt));
        let anchor = pos2(canvas_pt * 0.50, canvas_pt * 0.80);

        let ctx = egui::Context::default();
        theme::install_fonts(&ctx, "inter", &[]);
        let mut textures: HashMap<egui::TextureId, (usize, usize, Vec<[f32; 4]>)> = HashMap::new();

        let mut render_state = |st: &mut MascotState, sig: Signals, now: f64| -> image::RgbaImage {
            // Settle rig springs cleanly over 60 simulated steps so every state hits its crisp iconic peak!
            st.last_dt = 1.0 / 60.0;
            for step in 0..50 {
                let t = now - (49 - step) as f64 * (1.0 / 60.0);
                let pose = compute_pose(st, t);
                st.rig.step_with_gaze(&pose, mood_spec(st.mood), 1.0 / 60.0, 0.0, 0.0, 0.0, 0.0, 0.0);
            }
            let mut raw = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            raw.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(ppp);

            let mut out = ctx.run_ui(raw, |ui| {
                paint_with_scale(st, ui, anchor, screen, sig, now, 0.285, false);
            });
            for (id, deltas) in &out.textures_delta.set {
                for delta in deltas {
                    let (iw, ih, pixels): (usize, usize, Vec<[f32; 4]>) = match &delta.image {
                        egui::ImageData::Color(c) => (
                            c.size[0],
                            c.size[1],
                            c.pixels
                                .iter()
                                .map(|p| [p.r() as f32 / 255.0, p.g() as f32 / 255.0, p.b() as f32 / 255.0, p.a() as f32 / 255.0])
                                .collect(),
                        ),
                    };
                    if let Some(pos) = delta.pos {
                        if let Some((ew, _eh, edata)) = textures.get_mut(id) {
                            for y in 0..ih {
                                for x in 0..iw {
                                    edata[(pos[1] + y) * *ew + (pos[0] + x)] = pixels[y * iw + x];
                                }
                            }
                        }
                    } else {
                        textures.insert(*id, (iw, ih, pixels));
                    }
                }
            }
            out.textures_delta.clear();
            let primitives = ctx.tessellate(out.shapes, ppp);
            rasterize_egui_primitives(&primitives, &textures, size_px, ppp)
        };

        let mut all_entries: Vec<(String, std::path::PathBuf, image::RgbaImage)> = Vec::new();
        let moods: &[(&str, Mood)] = &[
            ("01_idle", Mood::Idle),
            ("02_chill", Mood::Chill),
            ("03_edm", Mood::Edm),
            ("04_sad", Mood::Sad),
            ("05_love", Mood::Love),
            ("06_sleep", Mood::Sleep),
            ("07_deep_sleep", Mood::DeepSleep),
            ("08_loading", Mood::Loading),
            ("09_offline", Mood::Offline),
            ("10_lyrics_karaoke", Mood::Lyrics),
            ("11_spatial", Mood::Spatial),
            ("12_dj", Mood::Dj),
            ("13_disco", Mood::Disco),
            ("14_max_vol", Mood::MaxVol),
        ];

        for &(name, mood) in moods {
            let mut st = MascotState::default();
            st.mood = mood;
            st.beat_phase = 1.75;
            let mut sig = base_sig();
            sig.playing = !matches!(mood, Mood::Idle | Mood::Sleep | Mood::DeepSleep | Mood::Offline);
            let img = render_state(&mut st, sig, 12.4);
            let path = moods_dir.join(format!("mochi_mood_{name}.png"));
            img.save(&path).unwrap();
            all_entries.push((format!("Mood: {name}"), path, img));
        }

        let actions: &[(&str, CuteAction)] = &[
            ("01_pet", CuteAction::Pet),
            ("02_knead", CuteAction::Knead),
            ("03_wash", CuteAction::Wash),
            ("04_stretch", CuteAction::Stretch),
            ("05_ear_twitch", CuteAction::EarTwitch),
            ("06_grumpy", CuteAction::Grumpy),
            ("07_pounce", CuteAction::Pounce),
            ("08_starstruck", CuteAction::Starstruck),
            ("10_left_paw", CuteAction::LeftPaw),
            ("11_right_paw", CuteAction::RightPaw),
            ("12_both_paws", CuteAction::BothPaws),
            ("13_sparkle_eyes", CuteAction::SparkleEyes),
            ("14_heart_eyes", CuteAction::HeartEyes),
            ("15_lightstick", CuteAction::Lightstick),
            ("16_push_cup", CuteAction::PushCup),
            ("17_puff_up", CuteAction::PuffUp),
            ("18_cardboard_box", CuteAction::CardboardBox),
            ("19_yarn_ball", CuteAction::YarnBall),
            ("20_toilet_paper", CuteAction::ToiletPaper),
            ("21_waterfall_cry", CuteAction::WaterfallCry),
            ("22_eat_pizza", CuteAction::EatPizza),
            ("23_christmas_tree", CuteAction::ChristmasTree),
            ("24_cozy_scarf", CuteAction::CozyScarf),
            ("25_hold_knife", CuteAction::HoldKnife),
            ("26_rain_umbrella", CuteAction::RainUmbrella),
            ("27_confused", CuteAction::Confused),
            ("28_low_battery", CuteAction::LowBattery),
            ("29_soul_burn", CuteAction::SoulBurn),
            ("30_sick_blanket", CuteAction::SickBlanket),
            ("31_bubble_bath", CuteAction::BubbleBath),
            ("32_toilet_time", CuteAction::ToiletTime),
            ("33_fishbowl", CuteAction::Fishbowl),
            ("34_play_guitar", CuteAction::PlayGuitar),
            ("35_play_piano", CuteAction::PlayPiano),
            ("36_play_drums", CuteAction::PlayDrums),
            ("37_play_trumpet", CuteAction::PlayTrumpet),
        ];

        for &(name, act) in actions {
            let mut st = MascotState::default();
            st.mood = Mood::Idle;
            st.beat_phase = 1.65;
            let dur = action_duration(act);
            let start = 10.0;
            let sample_now = start + dur * 0.48;
            st.trigger_action(act, start, false);
            let sig = base_sig();
            let img = render_state(&mut st, sig, sample_now);
            let path = actions_dir.join(format!("mochi_action_{name}.png"));
            img.save(&path).unwrap();
            all_entries.push((format!("Action: {name}"), path, img));
        }

        // Build crisp dark-card contact sheet preview (`mochi_all_states_preview.png`)
        let cols = 8u32;
        let rows = (all_entries.len() as u32).div_ceil(cols);
        let tile = 220u32;
        let mut sheet = image::RgbaImage::from_pixel(cols * tile, rows * tile, image::Rgba([22, 20, 32, 255]));
        for (idx, (_label, _path, img)) in all_entries.iter().enumerate() {
            let col = (idx as u32) % cols;
            let row = (idx as u32) / cols;
            let thumb = image::imageops::resize(img, tile, tile, image::imageops::FilterType::Triangle);
            image::imageops::overlay(&mut sheet, &thumb, (col * tile) as i64, (row * tile) as i64);
        }
        sheet.save(out_root.join("mochi_all_states_preview.png")).unwrap();
        eprintln!("EXPORTED_MOCHI_STATES={}", all_entries.len());
    }
}
