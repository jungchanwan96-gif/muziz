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
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use egui::{Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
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
    Mute,
    Shazam,
    DeepSleep,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CuteAction {
    Pet,
    Scratch,
    Knead,
    Wash,
    Stretch,
    Yawn,
    EarTwitch,
    Grumpy,
    Pounce,
    Starstruck,
    Startled,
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mouth {
    W,
    Open,
    Sad,
    Sleep,
    Wavy,
    Yawn,
    SingO,
    KaraokeO,
    KaraokeSmile,
    Mute,
    Grumpy,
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
            blush: false,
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
        Mood::Mute => MoodSpec {
            eyes: Eyes::Round,
            mouth: Mouth::Mute,
            blush: false,
            rim: [hex(0x1E293B), hex(0x2D5BFF), hex(0x7B8CFF), hex(0x475569), hex(0x1E293B)],
            belly: [hex(0x1E293B), hex(0x2D5BFF), hex(0x334155)],
            glow: hex(0x2D5BFF),
        },
        Mood::Shazam => MoodSpec {
            eyes: Eyes::Round,
            mouth: Mouth::W,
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
        CuteAction::Scratch => 1.5,
        CuteAction::Knead => 2.75,
        CuteAction::Wash => 2.55,
        CuteAction::Stretch => 2.55,
        CuteAction::Yawn => 2.45,
        CuteAction::EarTwitch => 1.15,
        CuteAction::Grumpy => 2.25,
        CuteAction::Pounce => 2.25,
        CuteAction::Starstruck => 1.95,
        CuteAction::Startled => 1.55,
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
        Mood::Mute => &[
            "Âm lượng nhỏ xíu luôn, vặn lên chút đi~",
            "Suỵt... đang ở chế độ thì thầm nè",
            "Nghe bé quá Mochi phải dỏng tai lên~",
            "Đang giữ yên lặng xíu hả?",
            "Khi nào xong việc mở lớn lại nha~",
            "Nhỏ dưới 10% rồi, gần như im ắng luôn",
            "Chế độ nghe lén siêu nhỏ đây sao~",
            "Yên tĩnh quá, chỉ thấy sóng nhạc chạy thôi",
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
        CuteAction::Scratch => &[
            "Mài móng chút cho đỡ buồn tay~",
            "Cào nhẹ một cái lấy phong độ ✦",
            "Đừng chọc nha, móng neon bén lắm đó",
            "Xoẹt xoẹt~ giãn tay chút xíu",
            "Ngứa tay quá làm vài đường chơi~",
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
        CuteAction::Yawn => &[
            "Oáp~ hơi lim dim mắt rồi nè...",
            "Ngáp một cái cho tỉnh táo lại nào~",
            "Haaa~ không gian êm dễ buồn ngủ ghê",
            "Nghỉ ngơi một chút cũng tốt mà~",
            "Oáp~ bật bài gì sôi động lên đi!",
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
        CuteAction::Startled => &[
            "Á!! Giật cả mình luôn đó!!",
            "Hú hồn, đang mơ mà bật nhạc bất ngờ!",
            "Tim đập thình thịch luôn nè > <",
            "Tỉnh ngủ trong vòng một nốt nhạc!!",
            "Bật nhạc đột ngột quá trời luôn!",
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
}

/// Continuously damped live rig & palette state so EVERY mood switch, cute action,
/// BPM change, color shift, and accessory entrance/exit melts seamlessly with zero snap/teleport.
#[derive(Clone, Copy)]
struct SmoothedRig {
    initialized: bool,
    scale_x: f32,
    scale_y: f32,
    dx: f32,
    dy: f32,
    rot_deg: f32,
    tail_rot_deg: f32,
    tail_dy: f32,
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
    alpha_paw_mute: f32,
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
            scale_x: 1.0,
            scale_y: 1.0,
            dx: 0.0,
            dy: 0.0,
            rot_deg: 0.0,
            tail_rot_deg: 0.0,
            tail_dy: 0.0,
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
            alpha_paw_mute: 0.0,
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
    fn step(&mut self, target: &RigPose, spec: MoodSpec, dt: f32) {
        if !self.initialized {
            self.initialized = true;
            self.scale_x = target.scale_x;
            self.scale_y = target.scale_y;
            self.dx = target.dx;
            self.dy = target.dy;
            self.rot_deg = target.rot_deg;
            self.tail_rot_deg = target.tail_rot_deg;
            self.tail_dy = target.tail_dy;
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
            self.alpha_paw_mute = if target.paw_mute { 1.0 } else { 0.0 };
            self.alpha_sleep_bubble = if target.sleep_bubble.is_some() { 1.0 } else { 0.0 };
            if let Some(p) = target.paw_l { self.paw_l = p; }
            if let Some(p) = target.paw_r { self.paw_r = p; }
            if let Some(p) = target.paw_wash { self.paw_wash = p; }
            if let Some(s) = target.sleep_bubble { self.sleep_bubble = s; }
            self.settling = false;
            return;
        }
        let k_pose = 1.0 - (-dt * 15.0).exp();
        let k_paw = 1.0 - (-dt * 17.0).exp();
        let k_alpha = 1.0 - (-dt * 10.5).exp();
        let k_col = 1.0 - (-dt * 8.0).exp();

        let mut max_alpha_err = 0.0f32;
        let damp_pose = |cur: &mut f32, tgt: f32, k: f32| {
            *cur += (tgt - *cur) * k;
        };
        let mut damp_alpha = |cur: &mut f32, tgt: f32, k: f32| {
            max_alpha_err = max_alpha_err.max((tgt - *cur).abs());
            *cur += (tgt - *cur) * k;
        };
        damp_pose(&mut self.scale_x, target.scale_x, k_pose);
        damp_pose(&mut self.scale_y, target.scale_y, k_pose);
        damp_pose(&mut self.dx, target.dx, k_pose);
        damp_pose(&mut self.dy, target.dy, k_pose);
        damp_pose(&mut self.rot_deg, target.rot_deg, k_pose);
        damp_pose(&mut self.tail_rot_deg, target.tail_rot_deg, k_pose);
        damp_pose(&mut self.tail_dy, target.tail_dy, k_pose);

        damp_alpha(&mut self.alpha_blush, if target.blush { 1.0 } else { 0.0 }, k_alpha);
        damp_alpha(&mut self.alpha_disco, if target.disco_phase.is_some() { 1.0 } else { 0.0 }, k_alpha);
        damp_alpha(&mut self.alpha_karaoke, if target.karaoke_phase.is_some() { 1.0 } else { 0.0 }, k_alpha);
        damp_alpha(&mut self.alpha_sonic, if target.sonic_phase.is_some() { 1.0 } else { 0.0 }, k_alpha);
        damp_alpha(&mut self.alpha_headphones, if target.headphones { 1.0 } else { 0.0 }, k_alpha);
        damp_alpha(&mut self.alpha_vinyl, if target.vinyl_deck { 1.0 } else { 0.0 }, k_alpha);
        damp_alpha(&mut self.alpha_paw_l, if target.paw_l.is_some() { 1.0 } else { 0.0 }, k_alpha);
        damp_alpha(&mut self.alpha_paw_r, if target.paw_r.is_some() { 1.0 } else { 0.0 }, k_alpha);
        damp_alpha(&mut self.alpha_paw_wash, if target.paw_wash.is_some() { 1.0 } else { 0.0 }, k_alpha);
        damp_alpha(&mut self.alpha_paw_mute, if target.paw_mute { 1.0 } else { 0.0 }, k_alpha);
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

        self.settling = max_alpha_err > 0.025 || col_delta > 3;
    }
}

pub struct MascotState {
    pub mood: Mood,
    pub active_action: Option<(CuteAction, f64)>, // (action, started_at)
    pub auto_idle: bool,
    pub speech_mode: SpeechMode,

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

    // Auto-idle & blink timers
    next_idle_action_at: f64,
    next_blink_at: f64,
    blink_until: f64,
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

    // Smooth interpolated rig & palette (zero-snap transitions)
    rig: SmoothedRig,
    last_dt: f32,

    // Lyrics + Spatial simultaneous randomizer
    combo_active: bool,
    combo_pick_lyrics: bool,
    combo_switch_at: f64,

    // Smoothed cursor tracking (-1..1)
    look_x: f32,
    look_y: f32,
    near_hover_secs: f32,
    last_pounce_at: f64,

    // Breakpoint-only, zero-repeat speech bubble engine
    was_hovered: bool,
    speech_text: String,
    speech_until: f64,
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
            next_blink_at: 0.0,
            blink_until: 0.0,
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
            last_dt: 1.0 / 60.0,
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
    pub fn new(auto_idle: bool) -> Self {
        Self { auto_idle, ..Self::default() }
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
            Mood::Mute => "m-mute",
            Mood::Shazam => "m-shazam",
            Mood::DeepSleep => "m-deepsleep",
        }
    }

    fn action_bank_key(a: CuteAction) -> &'static str {
        match a {
            CuteAction::Pet => "a-pet",
            CuteAction::Scratch => "a-scratch",
            CuteAction::Knead => "a-knead",
            CuteAction::Wash => "a-wash",
            CuteAction::Stretch => "a-stretch",
            CuteAction::Yawn => "a-yawn",
            CuteAction::EarTwitch => "a-ear",
            CuteAction::Grumpy => "a-grumpy",
            CuteAction::Pounce => "a-pounce",
            CuteAction::Starstruck => "a-star",
            CuteAction::Startled => "a-startled",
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
        self.party_style = preferred;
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
        // Action-specific burst particles matching the HTML spec.
        match action {
            CuteAction::Pet => {
                for (i, &sym) in ["♥", "prrr~", "✦", "♥"].iter().enumerate() {
                    let col = if i % 2 == 0 { hex(0xF396D8) } else { hex(0xC49BFF) };
                    let x = 0.25 + self.next_rand() * 0.50;
                    let y = 0.20 + self.next_rand() * 0.20;
                    self.spawn_particle(sym, col, now + i as f64 * 0.11, 1.9, x, y, if sym == "prrr~" { 10.5 } else { 12.5 }, false);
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
            CuteAction::Yawn => {
                self.spawn_particle("haaa~", hex(0xC49BFF), now + 0.45, 1.9, 0.48, 0.26, 10.5, false);
            }
            CuteAction::Starstruck => {
                for (i, &sym) in ["✦", "♥", "✦"].iter().enumerate() {
                    let col = if i % 2 == 0 { hex(0xFFA6D6) } else { hex(0xB98BFF) };
                    let x = 0.22 + self.next_rand() * 0.56;
                    self.spawn_particle(sym, col, now + i as f64 * 0.20, 1.9, x, 0.20, 12.5, false);
                }
            }
            _ => {}
        }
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
        for (i, &sym) in ["♥", "♡", "✦"].iter().enumerate() {
            let col = if i == 0 { hex(0xF396D8) } else if i == 1 { hex(0xFFB7E4) } else { hex(0xC49BFF) };
            let x = 0.24 + self.next_rand() * 0.52;
            self.spawn_particle(sym, col, now + i as f64 * 0.14, 2.0, x, 0.22, 12.0, false);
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
        if self.particles.len() >= 18 {
            self.particles.remove(0);
        }
        let dx_end = (self.next_rand() - 0.5) * 24.0;
        self.particles.push(Particle { text, color, born, lifetime, x_norm, y_norm, dx_end, size_px, teardrop });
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
                    self.trigger_action(CuteAction::Startled, now, true);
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
            if matches!(next_mood, Mood::Offline | Mood::Shazam | Mood::MaxVol | Mood::Mute) {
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

            // Breakpoint 2: High-priority system/alert mood changes (Search/Shazam, MaxVol, Mute, Offline).
            if mood_changed && matches!(self.mood, Mood::Offline | Mood::Shazam | Mood::MaxVol | Mood::Mute) {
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

        // 6. Auto-Idle random cute actions ONLY when NOT playing (`Idle` mood) — silent visuals, no bubble spam.
        if self.next_idle_action_at == 0.0 {
            self.next_idle_action_at = now + 7.5 + self.next_rand() as f64 * 4.5;
        }
        if self.auto_idle && !sig.playing && self.mood == Mood::Idle && self.active_action.is_none() && now >= self.next_idle_action_at {
            // All 11 visual cute actions from Image 2 (weighted naturally toward cozy cat habits).
            const POOL: &[CuteAction] = &[
                CuteAction::Wash,
                CuteAction::Knead,
                CuteAction::Stretch,
                CuteAction::Yawn,
                CuteAction::Scratch,
                CuteAction::EarTwitch,
                CuteAction::Pounce,
                CuteAction::Starstruck,
                CuteAction::Pet,
                CuteAction::Grumpy,
                CuteAction::Startled,
                CuteAction::Wash,
                CuteAction::Knead,
                CuteAction::Yawn,
                CuteAction::Stretch,
            ];
            let idx = (self.next_rand() * POOL.len() as f32) as usize;
            let chosen = POOL[idx.min(POOL.len() - 1)];
            self.trigger_action(chosen, now, false);
            self.next_idle_action_at = now + action_duration(chosen) + 7.0 + self.next_rand() as f64 * 5.0;
        } else if sig.playing {
            self.next_idle_action_at = now + 7.5 + self.next_rand() as f64 * 4.5;
        }

        // 7. Natural random blinking (only in Idle / Loading / Mute / Shazam when no action runs).
        if self.next_blink_at == 0.0 {
            self.next_blink_at = now + 2.6 + self.next_rand() as f64 * 3.0;
        }
        if now >= self.next_blink_at {
            if self.active_action.is_none() && matches!(self.mood, Mood::Idle | Mood::Loading | Mood::Mute | Mood::Shazam) {
                self.blink_until = now + 0.19;
            }
            self.next_blink_at = now + 2.6 + self.next_rand() as f64 * 3.4;
        }

        // 8. Ambient mood particles (when no exclusive action is active).
        self.particles.retain(|p| now < p.born + p.lifetime);
        if self.active_action.is_none() && now >= self.next_particle_at {
            match self.mood {
                Mood::Chill => {
                    let sym = self.pick(&["♪", "♫", "♬"]);
                    let cols = [hex(0x94B8FF), hex(0xC49BFF), hex(0xF4ECFF)];
                    let c = cols[(self.next_rand() * cols.len() as f32) as usize % cols.len()];
                    let x = 0.25 + self.next_rand() * 0.50;
                    self.spawn_particle(sym, c, now, 2.0, x, 0.20, 11.5, false);
                    self.next_particle_at = now + 0.95;
                }
                Mood::Edm => {
                    let sym = self.pick(&["✦", "♫", "♪"]);
                    let cols = [hex(0x5E8BFF), hex(0xC49BFF), hex(0xF396D8), hex(0xF4ECFF)];
                    let c = cols[(self.next_rand() * cols.len() as f32) as usize % cols.len()];
                    let x = 0.20 + self.next_rand() * 0.60;
                    self.spawn_particle(sym, c, now, 1.7, x, 0.18, 12.0, false);
                    self.next_particle_at = now + 0.58;
                }
                Mood::Love => {
                    let sym = self.pick(&["♥", "♡", "✦"]);
                    let cols = [hex(0xF396D8), hex(0xFFB7E4), hex(0xC49BFF)];
                    let c = cols[(self.next_rand() * cols.len() as f32) as usize % cols.len()];
                    let x = 0.24 + self.next_rand() * 0.52;
                    self.spawn_particle(sym, c, now, 1.9, x, 0.20, 12.0, false);
                    self.next_particle_at = now + 0.65;
                }
                Mood::Lyrics => {
                    let sym = self.pick(&["♪", "♫", "♬", "✦"]);
                    let cols = [hex(0xFFFFFF), hex(0xFFA6D6), hex(0xC49BFF), hex(0x94B8FF)];
                    let c = cols[(self.next_rand() * cols.len() as f32) as usize % cols.len()];
                    let x = 0.28 + self.next_rand() * 0.44;
                    self.spawn_particle(sym, c, now, 1.9, x, 0.20, 12.0, false);
                    self.next_particle_at = now + 0.56;
                }
                Mood::Dj => {
                    let sym = self.pick(&["⚡", "♫", "✦"]);
                    let cols = [hex(0x2D5BFF), hex(0xFFA6D6), hex(0xFFFFFF)];
                    let c = cols[(self.next_rand() * cols.len() as f32) as usize % cols.len()];
                    let x = 0.20 + self.next_rand() * 0.60;
                    self.spawn_particle(sym, c, now, 1.6, x, 0.20, 11.5, false);
                    self.next_particle_at = now + 0.55;
                }
                Mood::Disco => {
                    let sym = self.pick(&["✦", "♪", "♫", "•"]);
                    let cols = [hex(0x94B8FF), hex(0xC49BFF), hex(0xF396D8), hex(0xFFFFFF)];
                    let c = cols[(self.next_rand() * cols.len() as f32) as usize % cols.len()];
                    let x = 0.14 + self.next_rand() * 0.72;
                    self.spawn_particle(sym, c, now, 1.8, x, 0.24, 11.0, false);
                    self.next_particle_at = now + 0.52;
                }
                Mood::Sleep => {
                    let sym = self.pick(&["z", "Z", "zZ"]);
                    let x = 0.64 + self.next_rand() * 0.12;
                    self.spawn_particle(sym, hex(0xC49BFF), now, 2.2, x, 0.28, 10.5, false);
                    self.next_particle_at = now + 1.45;
                }
                Mood::DeepSleep => {
                    let x = 0.66 + self.next_rand() * 0.10;
                    self.spawn_particle("zZ", hex(0xB98BFF), now, 2.3, x, 0.30, 10.5, false);
                    self.next_particle_at = now + 1.85;
                }
                Mood::Sad => {
                    let left = self.next_rand() > 0.5;
                    self.spawn_particle("", hex(0x5E8BFF), now, 1.5, if left { 0.36 } else { 0.60 }, if left { 0.48 } else { 0.42 }, 4.0, true);
                    self.next_particle_at = now + 1.9;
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
    sys_muted: bool,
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
        if sys_muted || sys_vol <= 0.10 {
            return Mood::Mute;
        }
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

/// Exact SVG silhouette of Mochi Cat (`viewBox 420x340`, base on `y = 260`, center `x = 210`),
/// cached once in a `OnceLock` so zero heap allocations occur per frame.
fn cat_body_points() -> &'static [[f32; 2]] {
    static PTS: OnceLock<Vec<[f32; 2]>> = OnceLock::new();
    PTS.get_or_init(|| {
        let mut pts = Vec::with_capacity(64);
        pts.push([144.0, 260.0]);
        cubic([144.0, 260.0], [119.0, 258.0], [106.0, 233.0], [112.0, 200.0], 6, &mut pts);
        cubic([112.0, 200.0], [116.0, 177.0], [128.0, 165.0], [131.0, 151.0], 4, &mut pts);
        cubic([131.0, 151.0], [130.0, 132.0], [131.0, 115.0], [138.0, 111.0], 4, &mut pts);
        cubic([138.0, 111.0], [145.0, 107.0], [161.0, 116.0], [173.0, 124.0], 4, &mut pts);
        cubic([173.0, 124.0], [188.0, 118.0], [208.0, 116.0], [224.0, 119.0], 5, &mut pts);
        cubic([224.0, 119.0], [234.0, 106.0], [246.0, 95.0], [255.0, 97.0], 4, &mut pts);
        cubic([255.0, 97.0], [264.0, 99.0], [270.0, 119.0], [272.0, 136.0], 4, &mut pts);
        cubic([272.0, 136.0], [296.0, 152.0], [313.0, 187.0], [310.0, 223.0], 6, &mut pts);
        cubic([310.0, 223.0], [308.0, 247.0], [295.0, 258.0], [276.0, 260.0], 5, &mut pts);
        for i in 1..=4 {
            let t = i as f32 / 5.0;
            pts.push([276.0 + (144.0 - 276.0) * t, 260.0]);
        }
        pts
    })
}

fn cat_tail_points() -> &'static [[f32; 2]] {
    static PTS: OnceLock<Vec<[f32; 2]>> = OnceLock::new();
    PTS.get_or_init(|| {
        let mut pts = Vec::with_capacity(14);
        pts.push([288.0, 244.0]);
        cubic([288.0, 244.0], [310.0, 244.0], [326.0, 230.0], [322.0, 212.0], 7, &mut pts);
        cubic([322.0, 212.0], [320.0, 205.0], [325.0, 199.0], [331.0, 201.0], 4, &mut pts);
        pts
    })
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

/// Evaluate soft 3-point backlit inner belly bleed inside the pitch-black `#04050C` body.
fn sample_belly_color(belly: &[Color32; 3], rim: &[Color32; 5], svg_x: f32, svg_y: f32) -> Color32 {
    let mut r = 4.0f32;
    let mut g = 5.0f32;
    let mut b = 12.0f32;
    let add_radial = |r: &mut f32, g: &mut f32, b: &mut f32, cx: f32, cy: f32, rad: f32, c_inner: Color32, c_mid: Color32, peak_a: f32| {
        let d = ((svg_x - cx).hypot(svg_y - cy) / rad).clamp(0.0, 1.0);
        if d < 1.0 {
            let col = if d < 0.48 { theme::lerp_color(c_inner, c_mid, d / 0.48) } else { c_mid };
            let u = 1.0 - d;
            let fall = u * u * peak_a;
            *r += (col.r() as f32 - *r) * fall;
            *g += (col.g() as f32 - *g) * fall;
            *b += (col.b() as f32 - *b) * fall;
        }
    };
    // Exact bottom backlit positions in SVG coords (`y = 260` floor line)
    add_radial(&mut r, &mut g, &mut b, 152.0, 260.0, 74.0, belly[0], rim[0], 0.58);
    add_radial(&mut r, &mut g, &mut b, 212.0, 262.0, 62.0, belly[1], rim[3], 0.48);
    add_radial(&mut r, &mut g, &mut b, 268.0, 258.0, 72.0, belly[2], rim[4], 0.54);
    Color32::from_rgb(r.round().clamp(0.0, 255.0) as u8, g.round().clamp(0.0, 255.0) as u8, b.round().clamp(0.0, 255.0) as u8)
}

// ================================================================== Single-Motion Rig Pose

#[derive(Clone, Copy)]
struct RigPose {
    scale_x: f32,
    scale_y: f32,
    dy: f32,
    dx: f32,
    rot_deg: f32,
    tail_rot_deg: f32,
    tail_dy: f32,
    eyes: Eyes,
    mouth: Mouth,
    blush: bool,
    paw_l: Option<(f32, f32, f32)>, // (dx, dy, scale_y)
    paw_r: Option<(f32, f32, f32)>,
    paw_wash: Option<(f32, f32)>,
    paw_mute: bool,
    headphones: bool,
    sonic_phase: Option<f32>,
    vinyl_deck: bool,
    disco_phase: Option<f32>,
    karaoke_phase: Option<f32>,
    sleep_bubble: Option<f32>,
    loading_shimmer: Option<f32>,
    bass_ring: Option<f32>,
    fx_scratch: Option<f32>,
    fx_ear_arcs: Option<f32>,
    fx_shazam: Option<f32>,
    fx_grumpy: Option<f32>,
    fx_startled: Option<f32>,
}

fn compute_pose(st: &MascotState, now: f64) -> RigPose {
    let spec = mood_spec(st.mood);
    let bp = st.beat_phase;
    let mut pose = RigPose {
        scale_x: 1.0,
        scale_y: 1.0,
        dy: 0.0,
        dx: 0.0,
        rot_deg: 0.0,
        tail_rot_deg: 0.0,
        tail_dy: 0.0,
        eyes: spec.eyes,
        mouth: spec.mouth,
        blush: spec.blush,
        paw_l: None,
        paw_r: None,
        paw_wash: None,
        paw_mute: false,
        headphones: false,
        sonic_phase: None,
        vinyl_deck: false,
        disco_phase: None,
        karaoke_phase: None,
        sleep_bubble: None,
        loading_shimmer: None,
        bass_ring: None,
        fx_scratch: None,
        fx_ear_arcs: None,
        fx_shazam: None,
        fx_grumpy: None,
        fx_startled: None,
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
                } else if p < 0.60 {
                    let k = theme::smootherstep((p - 0.28) / 0.32);
                    pose.scale_x = 1.13 - 0.18 * k;
                    pose.scale_y = 0.86 + 0.21 * k;
                    pose.dy = 4.0 - 12.0 * k;
                } else {
                    let k = theme::smootherstep((p - 0.60) / 0.40);
                    pose.scale_x = 0.95 + 0.05 * k;
                    pose.scale_y = 1.07 - 0.07 * k;
                    pose.dy = -8.0 * (1.0 - k);
                }
                pose.tail_rot_deg = (((elapsed / 0.32) * TAU).sin() * 14.0 + 2.0) * env_io;
            }
            CuteAction::Scratch => {
                pose.eyes = Eyes::Edm;
                pose.mouth = Mouth::Open;
                pose.blush = false;
                let cyc = (elapsed / 0.72) * TAU;
                pose.scale_x = 1.0 + (0.01 + 0.03 * cyc.cos()) * env_io;
                pose.scale_y = 1.0 + (-0.01 - 0.03 * cyc.cos()) * env_io;
                pose.rot_deg = -2.4 * cyc.sin() * env_io;
                pose.dy = -2.5 * cyc.sin() * env_io;
                let sl = 0.5 - 0.5 * ((elapsed / 0.72) * TAU).cos();
                let sr = 0.5 - 0.5 * (((elapsed / 0.72) + 0.15) * TAU).cos();
                pose.paw_l = Some((-8.0 * sl * env_io, -22.0 * sl * env_io, 1.0));
                pose.paw_r = Some((8.0 * sr * env_io, -20.0 * sr * env_io, 1.0));
                pose.fx_scratch = Some((elapsed / 0.72).fract());
            }
            CuteAction::Knead => {
                pose.eyes = Eyes::Love;
                pose.mouth = Mouth::W;
                pose.blush = true;
                let cyc = (elapsed / 1.1) * TAU;
                pose.scale_x = 1.0 + 0.03 * env_io;
                pose.scale_y = 1.0 - 0.03 * env_io;
                pose.rot_deg = 1.8 * cyc.cos() * env_io;
                pose.dy = 1.0 * env_io;
                let l = cyc.sin();
                let r = (cyc + PI).sin();
                pose.paw_l = Some((0.0, (-7.0 * l.max(0.0) + 3.0 * (-l).max(0.0)) * env_io, 1.0 - 0.1 * (-l).max(0.0) * env_io));
                pose.paw_r = Some((0.0, (-7.0 * r.max(0.0) + 3.0 * (-r).max(0.0)) * env_io, 1.0 - 0.1 * (-r).max(0.0) * env_io));
            }
            CuteAction::Wash => {
                pose.eyes = Eyes::Chill;
                pose.mouth = Mouth::W;
                pose.blush = true;
                pose.rot_deg = (-0.5 + 2.5 * ((elapsed / 1.3) * TAU).cos()) * env_io;
                let w = (elapsed / 0.85) * TAU;
                pose.paw_wash = Some((w.cos() * 7.0 - 2.0, w.sin() * 8.0 - 8.0));
            }
            CuteAction::Stretch => {
                pose.eyes = Eyes::Love;
                pose.mouth = Mouth::W;
                pose.blush = false;
                if p < 0.24 {
                    let k = theme::smootherstep(p / 0.24);
                    pose.scale_x = 1.0 + 0.16 * k;
                    pose.scale_y = 1.0 - 0.15 * k;
                    pose.dy = 5.0 * k;
                } else if p < 0.56 {
                    let k = theme::smootherstep((p - 0.24) / 0.32);
                    pose.scale_x = 1.16 - 0.26 * k;
                    pose.scale_y = 0.85 + 0.33 * k;
                    pose.dy = 5.0 - 18.0 * k;
                } else {
                    let k = theme::smootherstep((p - 0.56) / 0.44);
                    pose.scale_x = 0.90 + 0.10 * k;
                    pose.scale_y = 1.18 - 0.18 * k;
                    pose.dy = -13.0 * (1.0 - k);
                }
                pose.tail_rot_deg = -22.0 * (p * PI).sin();
                pose.paw_l = Some((-10.0 * env_io, 4.0 * env_io, 0.88));
                pose.paw_r = Some((10.0 * env_io, 4.0 * env_io, 0.88));
            }
            CuteAction::Yawn => {
                pose.eyes = Eyes::Edm;
                pose.mouth = Mouth::Yawn;
                pose.blush = false;
                let s = (p * PI).sin();
                pose.scale_x = 1.0 - 0.05 * s;
                pose.scale_y = 1.0 + 0.09 * s;
                pose.dy = -8.0 * s;
            }
            CuteAction::EarTwitch => {
                pose.eyes = Eyes::Glance;
                pose.mouth = Mouth::W;
                pose.blush = false;
                pose.rot_deg = -(p * TAU * 1.5).sin() * 2.2 * (1.0 - p);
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
                pose.dy = 3.5 * env;
                pose.fx_grumpy = Some((elapsed / 0.55).fract());
            }
            CuteAction::Pounce => {
                pose.eyes = Eyes::Pounce;
                pose.mouth = Mouth::W;
                pose.blush = false;
                pose.tail_rot_deg = ((elapsed / 0.24) * TAU).sin() * 14.0 * env_io;
                if p < 0.54 {
                    let crouch = theme::smootherstep((p / 0.18).min(1.0));
                    pose.scale_x = 1.0 + 0.15 * crouch;
                    pose.scale_y = 1.0 - 0.20 * crouch;
                    pose.dy = 8.0 * crouch;
                    pose.rot_deg = ((p / 0.14) * TAU).sin() * 2.6 * crouch;
                } else if p < 0.76 {
                    let u = (p - 0.54) / 0.22;
                    let k = (u * PI).sin();
                    pose.scale_x = 1.0 - 0.10 * k;
                    pose.scale_y = 1.0 + 0.15 * k;
                    pose.dy = -22.0 * k;
                } else {
                    let k = theme::smootherstep((p - 0.76) / 0.24);
                    let land = (1.0 - k) * (k * PI).sin().max(0.0);
                    pose.scale_x = 1.0 + 0.06 * (1.0 - k);
                    pose.scale_y = 1.0 - 0.06 * (1.0 - k);
                    pose.dy = 2.0 * (1.0 - k) + land;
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
                pose.tail_rot_deg = ((elapsed / 0.28) * TAU).sin() * 14.0 * env_io;
            }
            CuteAction::Startled => {
                pose.eyes = Eyes::Startled;
                pose.mouth = Mouth::SingO;
                pose.blush = false;
                if p < 0.45 {
                    let k = (p / 0.45 * PI).sin();
                    pose.scale_x = 1.0 - 0.16 * k;
                    pose.scale_y = 1.0 + 0.26 * k;
                    pose.dy = -24.0 * k;
                } else {
                    let k = ((p - 0.45) / 0.55 * PI).sin();
                    pose.scale_x = 1.0 + 0.09 * k;
                    pose.scale_y = 1.0 - 0.09 * k;
                    pose.dy = 4.0 * k;
                }
                pose.fx_startled = Some(p);
            }
        }
        return pose;
    }

    // Base Mood Animations — driven by continuous monotonic `beat_phase` (ZERO phase jump on BPM change!)
    // and smooth C∞ raised-cosine curves (ZERO sharp abs(sin) cusps!).
    let t = now as f32;
    match st.mood {
        Mood::Idle => {
            let s = (t / 4.2 * TAU).sin() * 0.5 + 0.5;
            pose.scale_x = 1.0 + 0.024 * s;
            pose.scale_y = 1.0 - 0.024 * s;
            pose.dy = 1.2 * s;
            pose.tail_rot_deg = -4.0 + 13.0 * ((t / 3.8 * TAU).sin() * 0.5 + 0.5);
        }
        Mood::Chill => {
            let p = ((bp * 0.5).fract() as f32) * TAU;
            pose.rot_deg = -2.2 * p.cos();
            let bounce = 0.5 - 0.5 * (2.0 * p).cos();
            pose.scale_x = 1.028 - 0.043 * bounce;
            pose.scale_y = 0.972 + 0.050 * bounce;
            pose.dy = 1.0 - 5.0 * bounce;
            pose.tail_rot_deg = 1.5 + 11.5 * p.cos();
        }
        Mood::Edm => {
            let frac = bp.fract() as f32;
            let jump = 0.5 - 0.5 * (frac * TAU).cos();
            let punch = 0.75 + 0.50 * st.smooth_bass.clamp(0.0, 1.0);
            pose.scale_x = 1.09 - 0.16 * jump;
            pose.scale_y = 0.90 + 0.19 * jump;
            pose.dy = 2.5 - 16.5 * jump * punch.min(1.15);
            pose.tail_rot_deg = 2.0 + 16.0 * (((bp / 0.85).fract() as f32) * TAU).sin();
            pose.bass_ring = Some(frac);
        }
        Mood::Sad => {
            let s = (t / 5.4 * TAU).sin() * 0.5 + 0.5;
            pose.scale_x = 1.045 + 0.02 * s;
            pose.scale_y = 0.945 - 0.02 * s;
            pose.rot_deg = -1.5 + 3.0 * s;
            pose.dy = 3.0 + 2.0 * s;
            pose.tail_rot_deg = 16.0;
            pose.tail_dy = 4.0;
        }
        Mood::Love => {
            let frac = (now / 1.35).fract() as f32;
            let jump = 0.5 - 0.5 * (frac * TAU).cos();
            pose.scale_x = 1.035 - 0.07 * jump;
            pose.scale_y = 0.965 + 0.083 * jump;
            pose.dy = -9.0 * jump;
            pose.rot_deg = (frac * TAU).sin() * 1.5;
            pose.tail_rot_deg = 2.0 + 16.0 * ((now / 0.68).fract() as f32 * TAU).sin();
        }
        Mood::Sleep => {
            let s = (t / 5.8 * TAU).sin() * 0.5 + 0.5;
            pose.scale_x = 1.14 + 0.04 * s;
            pose.scale_y = 0.82 - 0.04 * s;
            pose.dy = 6.0 + 2.0 * s;
            pose.tail_rot_deg = 22.0;
            pose.tail_dy = 6.0;
        }
        Mood::Loading => {
            let s = (t / 2.8 * TAU).sin();
            pose.rot_deg = 3.5 * s;
            pose.scale_x = 1.0 + 0.015 * (0.5 - 0.5 * (t / 1.4 * TAU).cos());
            pose.scale_y = 1.0 - 0.015 * (0.5 - 0.5 * (t / 1.4 * TAU).cos());
            pose.tail_rot_deg = 2.5 + 6.5 * (t / 2.2 * TAU).sin();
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
            pose.tail_rot_deg = 14.0;
            pose.tail_dy = 3.0;
        }
        Mood::Lyrics => {
            // Karaoke stage performance: overhead spotlight, handheld glowing mesh mic,
            // expressive left paw, and soulful 6-phrase eye & singing-mouth choreography.
            let p = ((bp / 2.2).fract() as f32) * TAU;
            let sway = p.cos();
            let bounce = 0.5 - 0.5 * (2.0 * p).cos();
            pose.rot_deg = -4.2 * sway;
            pose.scale_x = 1.03 - 0.045 * bounce;
            pose.scale_y = 0.97 + 0.055 * bounce;
            pose.dy = -4.5 * bounce;
            pose.tail_rot_deg = 2.0 + 13.0 * sway;
            // Left paw lifted gently at the left chest/cheek in rhythm with the song.
            pose.paw_l = Some((-28.0 - 3.5 * sway, -38.0 - 4.5 * bounce, 0.96 + 0.06 * bounce));
            pose.karaoke_phase = Some((now * 0.85).fract() as f32);
            // Expressive 6-phrase vocal cycle matching the karaoke reference animation:
            // bright pink-sparkle eyes -> soulful closed belt (O) -> happy arched chorus (D).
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
            pose.headphones = true;
            pose.sonic_phase = Some((now / 2.8).fract() as f32);
        }
        Mood::Dj => {
            let p = (bp.fract() as f32) * TAU;
            pose.rot_deg = -3.2 * p.cos();
            let up = p.sin() * 0.5 + 0.5;
            pose.scale_x = 1.03 - 0.05 * up;
            pose.scale_y = 0.97 + 0.06 * up;
            pose.dy = -4.0 * up;
            pose.tail_rot_deg = 2.0 + 16.0 * p.sin();
            pose.vinyl_deck = true;
            pose.paw_l = Some((-4.0 + 10.0 * up, 2.0 - 5.0 * up, 1.0));
            pose.paw_r = Some((4.0 - 10.0 * up, -3.0 + 5.0 * up, 1.0));
        }
        Mood::Disco => {
            // Groovy disco boogie: continuous integrated beat_phase + C∞ smooth bounce!
            let p = ((bp / 1.45).fract() as f32) * TAU;
            let sway = p.cos();
            let bounce = 0.5 - 0.5 * (2.0 * p).cos();
            pose.rot_deg = -5.4 * sway;
            pose.scale_x = 1.04 - 0.06 * bounce;
            pose.scale_y = 0.96 + 0.07 * bounce;
            pose.dy = -5.5 * bounce;
            pose.tail_rot_deg = 3.0 + 15.0 * sway;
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
            pose.tail_rot_deg = 20.0;
        }
        Mood::Mute => {
            let s = (t / 5.2 * TAU).sin() * 0.5 + 0.5;
            pose.scale_x = 1.0 + 0.02 * s;
            pose.scale_y = 1.0 - 0.02 * s;
            pose.dy = 1.0 * s;
            pose.paw_mute = true;
            pose.tail_rot_deg = 18.0;
            pose.tail_dy = 4.0;
        }
        Mood::Shazam => {
            let s = (t / 2.6 * TAU).sin() * 0.5 + 0.5;
            pose.rot_deg = -10.0 - 3.0 * s;
            pose.scale_x = 0.98 - 0.01 * s;
            pose.scale_y = 1.03 + 0.01 * s;
            pose.dy = -2.0 - 2.0 * s;
            pose.fx_shazam = Some((now / 1.6).fract() as f32);
        }
        Mood::DeepSleep => {
            let s = (t / 5.6 * TAU).sin() * 0.5 + 0.5;
            pose.scale_x = 1.22 + 0.05 * s;
            pose.scale_y = 0.72 - 0.04 * s;
            pose.dy = 11.0 + 2.0 * s;
            pose.tail_rot_deg = 24.0;
            pose.tail_dy = 8.0;
            pose.sleep_bubble = Some(s);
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

/// Paint Mochi Neon perched on top of the floating player dock at `anchor_bottom_center`
/// (`pos2(play_button_center_x, floating_bar_top + 1.5)`).
pub fn paint_on_toolbar(
    st: &mut MascotState,
    ui: &mut Ui,
    anchor_bottom_center: Pos2,
    screen: Rect,
    sig: Signals,
    now: f64,
) {
    st.tick(sig, now);

    // Compact stage matching Image 1: ~60px body width (svg width 200 -> 60px => scale ≈ 0.30).
    let svg_scale = 0.285f32;
    let body_w = 200.0 * svg_scale; // ~57 px
    let body_h = 165.0 * svg_scale; // ~47 px
    let hit_rect = Rect::from_min_max(
        pos2(anchor_bottom_center.x - body_w * 0.52, anchor_bottom_center.y - body_h),
        pos2(anchor_bottom_center.x + body_w * 0.54, anchor_bottom_center.y + 2.0),
    );

    // Cursor tracking & hover pounce detection (gentle, never steals clicks outside body).
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let (goal_x, goal_y) = if st.active_action.is_some() {
        (0.0, 0.0)
    } else if let Some(p) = pointer {
        let center = hit_rect.center();
        let gx = ((p.x - center.x) / (screen.width().max(320.0) * 0.35)).clamp(-1.0, 1.0);
        let gy = ((p.y - center.y) / (screen.height().max(240.0) * 0.35)).clamp(-1.0, 1.0);
        (gx, gy)
    } else {
        (0.0, 0.0)
    };
    let dt = st.last_dt;
    let look_a = 1.0 - (-dt * 11.0).exp();
    st.look_x += (goal_x - st.look_x) * look_a;
    st.look_y += (goal_y - st.look_y) * look_a;

    // Gentle pounce reaction if cursor hovers close above Mochi while idle & not playing.
    if let Some(p) = pointer
        && !sig.playing
        && st.mood == Mood::Idle
        && st.active_action.is_none()
        && st.auto_idle
    {
        let dist = p.distance(hit_rect.center());
        if (34.0..=96.0).contains(&dist) && p.y < anchor_bottom_center.y {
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

    // Interactive body click & right-click menu.
    let resp = ui
        .interact(hit_rect, ui.scope_id().with("mochi-neon-mascot"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let hovered = resp.hovered();
    if hovered && !st.was_hovered {
        if matches!(st.mood, Mood::Sleep | Mood::DeepSleep) {
            st.wake(now, true);
        } else if st.speech_mode != SpeechMode::Off {
            let line = st.compose_contextual_line(st.mood, st.active_action.map(|(a, _)| a));
            st.speech_text = line;
        }
    }
    st.was_hovered = hovered;

    if resp.clicked() {
        st.wake(now, false);
        st.trigger_action(CuteAction::Pet, now, true);
    }

    // Compact right-click menu: Pet, Speech verbosity mode, Auto-Idle toggle.
    super::widgets::right_click_menu(&resp).show(|ui| {
        super::widgets::menu_body(ui, 184.0);
        if super::widgets::menu_action(ui, Some(theme::icon::HEART), "Vuốt ve Mochi") {
            st.trigger_action(CuteAction::Pet, now, true);
        }
        if super::widgets::menu_action(ui, Some(theme::icon::MIC_VOCAL), st.speech_mode.label()) {
            st.speech_mode = st.speech_mode.next();
            if st.speech_mode == SpeechMode::Off {
                st.speech_until = 0.0;
            }
        }
        let idle_label = if st.auto_idle { "Tự nghịch: Bật" } else { "Tự nghịch: Tắt" };
        if super::widgets::menu_action(ui, Some(theme::icon::SPARKLES), idle_label) {
            st.auto_idle = !st.auto_idle;
        }
    });

    let pose = compute_pose(st, now);
    let base_spec = mood_spec(st.mood);
    let spec = match sig.poster_rim {
        Some(poster) => poster_harmonized_spec(base_spec, poster),
        None => base_spec,
    };
    st.rig.step(&pose, spec, dt);
    let rig = st.rig;
    // Smooth sine-bell eyelid blink (0.0 = open, 1.0 = closed) instead of binary 1-frame snap.
    let blink_amt = if now < st.blink_until && matches!(pose.eyes, Eyes::Round | Eyes::KaraokeOpen) {
        let p = ((st.blink_until - now) / 0.19).clamp(0.0, 1.0) as f32;
        (p * PI).sin()
    } else {
        0.0
    };

    // SVG coordinate (210, 260) maps directly to `anchor_bottom_center`.
    let floor_origin = anchor_bottom_center;
    let to_screen_raw = |sx: f32, sy: f32| -> Pos2 {
        pos2(floor_origin.x + (sx - 210.0) * svg_scale, floor_origin.y + (sy - 260.0) * svg_scale)
    };

    // Transform point inside `#cat-body-rig` (pivot `(210, 258)`) using smoothly damped `rig`.
    let rad = rig.rot_deg.to_radians();
    let (sin_r, cos_r) = rad.sin_cos();
    let to_body = |sx: f32, sy: f32| -> Pos2 {
        let lx = (sx - 210.0) * rig.scale_x;
        let ly = (sy - 258.0) * rig.scale_y;
        let rx = lx * cos_r - ly * sin_r + rig.dx;
        let ry = lx * sin_r + ly * cos_r + rig.dy;
        pos2(floor_origin.x + rx * svg_scale, floor_origin.y + (ry - 2.0) * svg_scale)
    };

    let painter = ui.painter();

    // 1. Delicate EDM bass pulse ring right on the dock's top border (no white horizontal bar).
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

    // 3. Short stubby neon tail (rotated around hip `(288, 240)`).
    {
        let tail_svg = cat_tail_points();
        let tr = rig.tail_rot_deg.to_radians();
        let (ts, tc) = tr.sin_cos();
        let tail_pts: Vec<Pos2> = tail_svg
            .iter()
            .map(|&[x, y]| {
                let lx = x - 288.0;
                let ly = y - 240.0;
                let rx = 288.0 + lx * tc - ly * ts;
                let ry = 240.0 + lx * ts + ly * tc + rig.tail_dy;
                to_body(rx, ry)
            })
            .collect();
        let tail_col = rig.rim[4];
        painter.add(egui::Shape::line(tail_pts.clone(), Stroke::new(17.0 * svg_scale, theme::with_alpha(tail_col, 0.24))));
        painter.add(egui::Shape::line(tail_pts.clone(), Stroke::new(12.5 * svg_scale, theme::with_alpha(tail_col, 0.85))));
        painter.add(egui::Shape::line(tail_pts.clone(), Stroke::new(9.2 * svg_scale, theme::with_alpha(hex(0xF4ECFF), 0.58))));
        painter.add(egui::Shape::line(tail_pts, Stroke::new(6.8 * svg_scale, hex(0x04050C))));
    }

    // 4. Cat silhouette points & screen positions.
    let body_svg = cat_body_points();
    let body_scr: Vec<Pos2> = body_svg.iter().map(|&[x, y]| to_body(x, y)).collect();

    // A) Outer velvety neon halo (single crisp halo pass for 3x lighter GPU draw calls).
    paint_gradient_closed_stroke(painter, body_svg, &body_scr, &rig.rim, 10.5 * svg_scale, 0.24);

    // B & C) Pitch-black velvety body + smooth 3-point inner belly ambient bleed (GPU triangle fan).
    {
        let mut mesh = egui::Mesh::default();
        let center_scr = to_body(210.0, 195.0);
        let center_col = sample_belly_color(&rig.belly, &rig.rim, 210.0, 195.0);
        mesh.vertices.push(egui::epaint::Vertex { pos: center_scr, uv: Pos2::ZERO, color: center_col });
        // Mid-ring at 62% toward boundary gives silky radial falloff inside the belly!
        let n = body_svg.len();
        for &[x, y] in body_svg {
            let mx = 210.0 + (x - 210.0) * 0.62;
            let my = 195.0 + (y - 195.0) * 0.62;
            mesh.vertices.push(egui::epaint::Vertex {
                pos: to_body(mx, my),
                uv: Pos2::ZERO,
                color: sample_belly_color(&rig.belly, &rig.rim, mx, my),
            });
        }
        for (&[x, y], &pos) in body_svg.iter().zip(body_scr.iter()) {
            mesh.vertices.push(egui::epaint::Vertex {
                pos,
                uv: Pos2::ZERO,
                color: sample_belly_color(&rig.belly, &rig.rim, x, y),
            });
        }
        let n_u32 = n as u32;
        for i in 0..n_u32 {
            let next = (i + 1) % n_u32;
            let m0 = 1 + i;
            let m1 = 1 + next;
            let o0 = 1 + n_u32 + i;
            let o1 = 1 + n_u32 + next;
            mesh.indices.extend_from_slice(&[0, m0, m1]);
            mesh.indices.extend_from_slice(&[m0, o0, o1, m0, o1, m1]);
        }
        painter.add(egui::Shape::mesh(mesh));
    }

    // E) Soft inner ears.
    let ear_col = theme::with_alpha(hex(0xFFB7E4), 0.36);
    painter.add(egui::Shape::convex_polygon(
        vec![to_body(139.0, 144.0), to_body(141.0, 119.0), to_body(163.0, 130.0)],
        ear_col,
        Stroke::NONE,
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![to_body(232.0, 124.0), to_body(254.0, 106.0), to_body(263.0, 132.0)],
        ear_col,
        Stroke::NONE,
    ));

    // D) Crisp luminous rim edge + white-lavender core edge.
    paint_gradient_closed_stroke(painter, body_svg, &body_scr, &rig.rim, 3.8 * svg_scale, 0.96);
    painter.add(egui::Shape::closed_line(body_scr.clone(), Stroke::new((1.3 * svg_scale).max(0.75), theme::with_alpha(hex(0xF4ECFF), 0.75))));

    // Loading rim shimmer sweep.
    if let Some(sh) = pose.loading_shimmer {
        let n = body_scr.len();
        let start = (sh * n as f32) as usize % n;
        let seg_len = (n / 6).max(4);
        let shimmer_pts: Vec<Pos2> = (0..seg_len).map(|k| body_scr[(start + k) % n]).collect();
        painter.add(egui::Shape::line(shimmer_pts, Stroke::new(4.2 * svg_scale, theme::with_alpha(Color32::WHITE, 0.92))));
    }

    // H) Delicate fading whiskers (with slight cursor parallax).
    let (wx, wy) = (st.look_x * 3.0, st.look_y * 2.2);
    let w_left = [
        ([132.0, 182.0], [110.0, 181.0], [86.0, 188.0]),
        ([130.0, 190.0], [110.0, 192.0], [90.0, 201.0]),
        ([132.0, 198.0], [114.0, 203.0], [100.0, 214.0]),
    ];
    for (p0, p1, p2) in w_left {
        let mut pts = vec![p0];
        quad(p0, p1, p2, 6, &mut pts);
        let scr: Vec<Pos2> = pts.iter().map(|&[x, y]| to_body(x + wx, y + wy)).collect();
        painter.add(egui::Shape::line(scr, Stroke::new(0.85, theme::with_alpha(hex(0x94B8FF), 0.55))));
    }
    let w_right = [
        ([288.0, 146.0], [304.0, 135.0], [322.0, 126.0]),
        ([294.0, 154.0], [312.0, 148.0], [330.0, 146.0]),
        ([298.0, 162.0], [316.0, 160.0], [334.0, 162.0]),
    ];
    for (p0, p1, p2) in w_right {
        let mut pts = vec![p0];
        quad(p0, p1, p2, 6, &mut pts);
        let scr: Vec<Pos2> = pts.iter().map(|&[x, y]| to_body(x + wx, y + wy)).collect();
        painter.add(egui::Shape::line(scr, Stroke::new(0.85, theme::with_alpha(hex(0xFFB7E4), 0.55))));
    }

    // 5. Face layer (smooth cursor tracking).
    let strength = if matches!(st.mood, Mood::Sleep | Mood::DeepSleep) { 2.2 } else { 8.5 };
    let (fx, fy) = (st.look_x * strength, st.look_y * strength * 0.68);
    let to_face = |sx: f32, sy: f32| to_body(sx + fx, sy + fy);

    if rig.alpha_blush > 0.015 {
        let blush_col = theme::with_alpha(hex(0xF396D8), 0.72 * rig.alpha_blush);
        paint_ellipse_filled(painter, to_face(157.0, 176.0), 10.5 * svg_scale, 5.4 * svg_scale, blush_col);
        paint_ellipse_filled(painter, to_face(259.0, 160.0), 10.5 * svg_scale, 5.4 * svg_scale, blush_col);
    }

    paint_eyes(painter, &to_face, svg_scale, pose.eyes, blink_amt, now as f32);
    paint_mouth(painter, &to_face, svg_scale, pose.mouth);

    // Deep sleep translucent breathing bubble (fades smoothly in/out).
    if rig.alpha_sleep_bubble > 0.015 {
        let sb = rig.sleep_bubble;
        let a = rig.alpha_sleep_bubble;
        let r = (10.5 * (0.55 + 0.73 * sb)) * svg_scale;
        let bc = to_face(222.0, 165.0);
        painter.circle_filled(bc, r, theme::with_alpha(hex(0xB98BFF), (0.28 + 0.14 * sb) * a));
        painter.circle_stroke(bc, r, Stroke::new(1.0, theme::with_alpha(hex(0xC49BFF), 0.78 * a)));
        painter.circle_filled(bc + vec2(-r * 0.3, -r * 0.3), (r * 0.28).max(0.8), theme::with_alpha(Color32::WHITE, 0.75 * a));
    }

    // 6. Accessories: Neon Headphones (`Spatial`), Mini Vinyl Deck (`Dj`), Paws — all alpha-faded!
    if rig.alpha_headphones > 0.015 {
        let a = rig.alpha_headphones;
        let mut arc = vec![[118.0, 178.0]];
        cubic([118.0, 178.0], [118.0, 96.0], [286.0, 78.0], [298.0, 158.0], 18, &mut arc);
        let scr: Vec<Pos2> = arc.iter().map(|&[x, y]| to_body(x, y)).collect();
        painter.add(egui::Shape::line(scr.clone(), Stroke::new(6.0 * svg_scale, theme::with_alpha(rig.glow, 0.45 * a))));
        painter.add(egui::Shape::line(scr.clone(), Stroke::new(3.6 * svg_scale, theme::with_alpha(rig.rim[2], a))));
        painter.add(egui::Shape::line(scr, Stroke::new(1.1, theme::with_alpha(Color32::WHITE, a))));
        for (cx, cy, col) in [(112.0, 180.0, rig.rim[1]), (297.0, 160.0, rig.rim[3])] {
            let cup = Rect::from_center_size(to_body(cx, cy), vec2(18.0 * svg_scale, 36.0 * svg_scale));
            painter.rect_filled(cup, 9.0 * svg_scale, theme::with_alpha(hex(0x07091C), a));
            painter.rect_stroke(cup, 9.0 * svg_scale, Stroke::new(1.5, theme::with_alpha(col, a)), StrokeKind::Middle);
        }
    }

    if rig.alpha_vinyl > 0.015 {
        let a = rig.alpha_vinyl;
        let vc = to_body(210.0, 256.0);
        paint_ellipse_filled(painter, vc, 74.0 * svg_scale, 12.0 * svg_scale, theme::with_alpha(hex(0x07091C), a));
        paint_ellipse_stroke(painter, vc, 74.0 * svg_scale, 12.0 * svg_scale, Stroke::new(1.4, theme::with_alpha(rig.rim[2], a)));
        paint_ellipse_stroke(painter, vc, 52.0 * svg_scale, 7.5 * svg_scale, Stroke::new(0.8, theme::with_alpha(hex(0x94B8FF), 0.65 * a)));
        paint_ellipse_filled(painter, vc, 18.0 * svg_scale, 3.2 * svg_scale, theme::with_alpha(hex(0xF396D8), 0.88 * a));
    }

    if rig.alpha_paw_l > 0.015 {
        let (dx, dy, sy) = rig.paw_l;
        paint_paw(painter, to_body(174.0 + dx, 250.0 + dy), svg_scale, sy, rig.rim[1], hex(0xF4ECFF), rig.alpha_paw_l);
    }
    if rig.alpha_paw_r > 0.015 {
        let (dx, dy, sy) = rig.paw_r;
        paint_paw(painter, to_body(246.0 + dx, 248.0 + dy), svg_scale, sy, rig.rim[4], hex(0xF4ECFF), rig.alpha_paw_r);
    }
    if rig.alpha_paw_wash > 0.015 {
        let (dx, dy) = rig.paw_wash;
        paint_paw(painter, to_body(162.0 + dx, 186.0 + dy), svg_scale * 0.9, 1.0, rig.rim[3], hex(0xFFB7E4), rig.alpha_paw_wash);
    }
    if rig.alpha_paw_mute > 0.015 {
        paint_paw(painter, to_body(210.0, 176.0), svg_scale * 0.95, 1.0, rig.rim[2], hex(0x94B8FF), rig.alpha_paw_mute);
    }
    if rig.alpha_karaoke > 0.015 {
        let kp = pose.karaoke_phase.unwrap_or_else(|| (now * 0.85).fract() as f32);
        paint_karaoke_mic(painter, &to_body, svg_scale, kp, now as f32, rig.alpha_karaoke);
    }

    // 7. Action & Mood FX overlays.
    if let Some(sf) = pose.fx_scratch {
        let a = if sf < 0.35 { sf / 0.35 } else { (1.0 - (sf - 0.35) / 0.65).max(0.0) };
        let dy_s = -6.0 + 18.0 * sf;
        for (x0, x1, col) in [(190.0, 194.0, hex(0x5E8BFF)), (207.0, 211.0, hex(0xC49BFF)), (224.0, 228.0, hex(0xF396D8))] {
            painter.line_segment([to_body(x0, 204.0 + dy_s), to_body(x1, 240.0 + dy_s)], Stroke::new(2.0, theme::with_alpha(col, a * 0.92)));
            painter.line_segment([to_body(x0, 204.0 + dy_s), to_body(x1, 240.0 + dy_s)], Stroke::new(0.8, theme::with_alpha(Color32::WHITE, a * 0.8)));
        }
    }
    if let Some(ef) = pose.fx_ear_arcs {
        let a = (ef * PI).sin() * 0.92;
        let off = ef * 7.0;
        let mut a1 = vec![[271.0 + off, 95.0 - off]];
        quad([271.0 + off, 95.0 - off], [281.0 + off, 101.0 - off], [279.0 + off, 112.0 - off], 6, &mut a1);
        painter.add(egui::Shape::line(a1.iter().map(|&[x, y]| to_body(x, y)).collect(), Stroke::new(1.5, theme::with_alpha(hex(0x94B8FF), a))));
    }
    if let Some(shf) = pose.fx_shazam {
        let a = 0.55 + 0.45 * (shf * TAU).sin().abs();
        painter.text(to_body(286.0, 96.0), egui::Align2::CENTER_CENTER, "?", theme::bold(13.0), theme::with_alpha(hex(0x94B8FF), a));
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

    // 8. Floating Particles (`♪ ♫ ♥ zZ prrr~ ✦` & teardrops).
    for p in &st.particles {
        if now < p.born {
            continue;
        }
        let f = ((now - p.born) / p.lifetime).clamp(0.0, 1.0) as f32;
        let alpha = if f < 0.20 { f / 0.20 } else { (1.0 - (f - 0.20) / 0.80).max(0.0) };
        let px = hit_rect.left() + p.x_norm * hit_rect.width() + p.dx_end * f;
        if p.teardrop {
            let py = hit_rect.top() + p.y_norm * hit_rect.height() + 18.0 * f * f;
            painter.circle_filled(pos2(px, py), 2.1, theme::with_alpha(p.color, alpha * 0.9));
        } else {
            let py = hit_rect.top() + p.y_norm * hit_rect.height() - 34.0 * (1.0 - (1.0 - f).powi(2));
            painter.text(pos2(px, py), egui::Align2::CENTER_CENTER, p.text, theme::semibold(p.size_px), theme::with_alpha(p.color, alpha));
        }
    }

    // 9. Frosted Indigo Speech Bubble — breakpoint-driven + hover/click (respects SpeechMode::Off).
    let show_bubble = st.speech_mode != SpeechMode::Off
        && (hovered || now < st.speech_until)
        && !st.speech_text.is_empty();
    let bubble_a = theme::anim_bool(ui.ctx(), ui.scope_id().with("mochi-bubble-a"), show_bubble, 0.16);
    let bubble_fading = bubble_a > 0.02 && bubble_a < 0.98;
    if bubble_a > 0.02 && !st.speech_text.is_empty() {
        let galley = ui.fonts_mut(|f| f.layout_no_wrap(st.speech_text.clone(), theme::semibold(11.5), theme::with_alpha(hex(0xF4ECFF), bubble_a)));
        let pad_x = 10.0;
        let pad_y = 5.5;
        let bw = galley.size().x + pad_x * 2.0;
        let bh = galley.size().y + pad_y * 2.0;
        let bx = (anchor_bottom_center.x - bw * 0.5).clamp(screen.left() + 12.0, screen.right() - bw - 12.0);
        let by = hit_rect.top() - bh - 10.0 + (1.0 - bubble_a) * 4.0;
        let brect = Rect::from_min_size(pos2(bx, by), vec2(bw, bh));

        // Soft indigo glass bubble matching HTML `#speech-bubble`.
        let bg = Color32::from_rgba_unmultiplied(15, 19, 54, (224.0 * bubble_a) as u8);
        let border = theme::with_alpha(hex(0xC49BFF), 0.34 * bubble_a);
        painter.rect_filled(brect.expand(2.0), bh * 0.5 + 2.0, theme::with_alpha(rig.glow, 0.16 * bubble_a));
        painter.rect_filled(brect, bh * 0.5, bg);
        painter.rect_stroke(brect, bh * 0.5, Stroke::new(1.0, border), StrokeKind::Inside);
        // Tiny downward pointer triangle toward Mochi's head
        let tx = anchor_bottom_center.x.clamp(brect.left() + 12.0, brect.right() - 12.0);
        painter.add(egui::Shape::convex_polygon(
            vec![pos2(tx - 4.5, brect.bottom() - 0.5), pos2(tx + 4.5, brect.bottom() - 0.5), pos2(tx, brect.bottom() + 4.5)],
            bg,
            Stroke::NONE,
        ));
        painter.galley(pos2(brect.left() + pad_x, brect.top() + pad_y), galley, theme::with_alpha(hex(0xF4ECFF), bubble_a));
    }

    // 10. Cool-running, fluid repaint pacing (zero overheating on long sessions!):
    // - Active transitions (mood/color/accessory crossfade, cute actions, hover, bubble fade, blink):
    //   crisp 60 FPS (`16 ms`) — never forces 120 Hz ProMotion for a 57px mascot!
    // - Steady playback / particles: fluid 30 FPS (`33 ms`) — zero jump with SmoothedRig + monotonic phase.
    // - Paused Idle breathing: calm 10 FPS (`100 ms`), Sleep: ~6 FPS (`180 ms`), Unfocused paused: 1 Hz (~0% CPU).
    let focused = ui.input(|i| i.focused);
    let p = crate::fullscreen::power_state();
    let constrained = p.low_power_mode || p.thermal_high;
    if !focused && !sig.playing && st.active_action.is_none() && !bubble_fading && !rig.settling && st.particles.is_empty() {
        super::pace::repaint_after(ui.ctx(), std::time::Duration::from_millis(1000));
    } else if rig.settling || st.active_action.is_some() || hovered || bubble_fading || blink_amt > 0.01 {
        let ms = if !focused { 42 } else if constrained { 33 } else { 16 };
        super::pace::repaint_after(ui.ctx(), std::time::Duration::from_millis(ms));
    } else if sig.playing || !st.particles.is_empty() {
        let ms = if !focused { 66 } else if constrained { 45 } else { 33 };
        super::pace::repaint_after(ui.ctx(), std::time::Duration::from_millis(ms));
    } else if matches!(st.mood, Mood::Sleep | Mood::DeepSleep) {
        super::pace::repaint_after(ui.ctx(), std::time::Duration::from_millis(180));
    } else {
        let ms = if constrained { 160 } else { 100 };
        super::pace::repaint_after(ui.ctx(), std::time::Duration::from_millis(ms));
    }
}

fn paint_gradient_closed_stroke(
    painter: &egui::Painter,
    svg_pts: &[[f32; 2]],
    scr_pts: &[Pos2],
    rim: &[Color32; 5],
    width: f32,
    alpha: f32,
) {
    let n = scr_pts.len();
    for i in 0..n {
        let j = (i + 1) % n;
        let mx = (svg_pts[i][0] + svg_pts[j][0]) * 0.5;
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

fn paint_paw(painter: &egui::Painter, center: Pos2, sc: f32, scale_y: f32, rim: Color32, pad_col: Color32, alpha: f32) {
    let rx = 13.0 * sc;
    let ry = 9.5 * sc * scale_y;
    paint_ellipse_filled(painter, center, rx, ry, theme::with_alpha(hex(0x04050C), alpha));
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
    painter.add(egui::Shape::closed_line(paw_pts.clone(), Stroke::new((5.6 * sc).max(2.0), theme::with_alpha(hex(0xFFA6D6), 0.32 * a))));
    painter.add(egui::Shape::convex_polygon(paw_pts.clone(), theme::with_alpha(hex(0x04050C), a), Stroke::NONE));
    painter.add(egui::Shape::closed_line(paw_pts, Stroke::new((2.6 * sc).max(1.05), theme::with_alpha(hex(0xFFA6D6), 0.96 * a))));
    // Tiny curved inner paw highlight matching reference video
    let mut inner_arc = Vec::with_capacity(7);
    for i in 0..=6 {
        let ang = -0.85 + (i as f32 / 6.0) * 1.45;
        let (sa, ca) = ang.sin_cos();
        inner_arc.push(grip + perp * (ca * paw_rx * 0.52) - dir * (sa * paw_ry * 0.45 + paw_ry * 0.12));
    }
    painter.add(egui::Shape::line(inner_arc, Stroke::new((1.5 * sc).max(0.75), theme::with_alpha(hex(0xFFB7E4), 0.85 * a))));
}

fn paint_eyes(painter: &egui::Painter, to_face: &impl Fn(f32, f32) -> Pos2, sc: f32, eyes: Eyes, blink_amt: f32, t: f32) {
    let w = (3.2 * sc).max(1.25);
    match eyes {
        Eyes::Round => {
            let ry = (7.2 - 6.4 * blink_amt) * sc;
            paint_ellipse_filled(painter, to_face(176.0, 163.0), 6.6 * sc, ry, Color32::WHITE);
            paint_ellipse_filled(painter, to_face(242.0, 151.0), 6.6 * sc, ry, Color32::WHITE);
        }
        Eyes::Glance => {
            paint_ellipse_filled(painter, to_face(181.0, 160.0), 6.6 * sc, 7.2 * sc, Color32::WHITE);
            paint_ellipse_filled(painter, to_face(247.0, 148.0), 6.6 * sc, 7.2 * sc, Color32::WHITE);
        }
        Eyes::Chill | Eyes::Love => {
            let col = if eyes == Eyes::Love { Color32::WHITE } else { hex(0xF4ECFF) };
            let lift = if eyes == Eyes::Love { 12.0 } else { 8.0 };
            for (x0, y0, cx, cy, x1, y1) in [
                (167.0, 164.0, 176.0, 164.0 - lift, 185.0, 163.0),
                (233.0, 152.0, 242.0, 152.0 - lift, 251.0, 151.0),
            ] {
                let mut pts = vec![[x0, y0]];
                quad([x0, y0], [cx, cy], [x1, y1], 8, &mut pts);
                painter.add(egui::Shape::line(pts.iter().map(|&[x, y]| to_face(x, y)).collect(), Stroke::new(w, col)));
            }
        }
        Eyes::Edm => {
            painter.add(egui::Shape::line(vec![to_face(168.0, 157.0), to_face(182.0, 163.0), to_face(168.0, 169.0)], Stroke::new(w, Color32::WHITE)));
            painter.add(egui::Shape::line(vec![to_face(250.0, 145.0), to_face(236.0, 151.0), to_face(250.0, 157.0)], Stroke::new(w, Color32::WHITE)));
        }
        Eyes::Sad => {
            for (cx, cy) in [(176.0, 164.0), (242.0, 152.0)] {
                paint_ellipse_filled(painter, to_face(cx, cy), 8.0 * sc, 8.5 * sc, hex(0x94B8FF));
                painter.circle_filled(to_face(cx - 2.5, cy - 3.0), (2.7 * sc).max(0.9), Color32::WHITE);
                painter.circle_filled(to_face(cx + 3.0, cy + 3.0), (1.3 * sc).max(0.6), Color32::WHITE);
            }
        }
        Eyes::Sleep | Eyes::Spatial => {
            let (col, dip) = if eyes == Eyes::Spatial { (hex(0xF4ECFF), 10.0) } else { (hex(0xC49BFF), 4.0) };
            for (x0, y0, x1, y1) in [(167.0, 163.0, 185.0, 162.0), (233.0, 151.0, 251.0, 150.0)] {
                let mut pts = vec![[x0, y0]];
                quad([x0, y0], [(x0 + x1) * 0.5, y0 + dip], [x1, y1], 8, &mut pts);
                painter.add(egui::Shape::line(pts.iter().map(|&[x, y]| to_face(x, y)).collect(), Stroke::new(w * 0.9, col)));
            }
        }
        Eyes::Offline => {
            let st = Stroke::new(w, hex(0x94B8FF));
            for (x0, y0, x1, y1) in [(170.0, 157.0, 182.0, 169.0), (236.0, 145.0, 248.0, 157.0)] {
                painter.line_segment([to_face(x0, y0), to_face(x1, y1)], st);
                painter.line_segment([to_face(x1, y0), to_face(x0, y1)], st);
            }
        }
        Eyes::Grumpy => {
            let st = Stroke::new(w, hex(0xF4ECFF));
            painter.line_segment([to_face(167.0, 160.0), to_face(185.0, 164.0)], st);
            paint_ellipse_filled(painter, to_face(179.0, 166.0), 4.5 * sc, 3.4 * sc, Color32::WHITE);
            painter.line_segment([to_face(233.0, 152.0), to_face(251.0, 148.0)], st);
            paint_ellipse_filled(painter, to_face(245.0, 154.0), 4.5 * sc, 3.4 * sc, Color32::WHITE);
        }
        Eyes::Pounce => {
            for (cx, cy) in [(176.0, 163.0), (242.0, 151.0)] {
                paint_ellipse_filled(painter, to_face(cx, cy), 9.5 * sc, 10.2 * sc, Color32::WHITE);
                painter.circle_filled(to_face(cx - 3.0, cy - 4.0), (2.6 * sc).max(0.9), hex(0xC49BFF));
            }
        }
        Eyes::Starstruck => {
            for (cx, cy) in [(176.0, 163.0), (242.0, 151.0)] {
                let star = vec![
                    to_face(cx, cy - 12.0),
                    to_face(cx + 3.0, cy - 3.0),
                    to_face(cx + 12.0, cy),
                    to_face(cx + 3.0, cy + 3.0),
                    to_face(cx, cy + 12.0),
                    to_face(cx - 3.0, cy + 3.0),
                    to_face(cx - 12.0, cy),
                    to_face(cx - 3.0, cy - 3.0),
                ];
                // 4-point star as two crisp crossing diamonds
                painter.add(egui::Shape::convex_polygon(vec![star[0], star[1], star[4], star[7]], Color32::WHITE, Stroke::NONE));
                painter.add(egui::Shape::convex_polygon(vec![star[2], star[3], star[6], star[5]], Color32::WHITE, Stroke::NONE));
            }
        }
        Eyes::Startled => {
            for (cx, cy) in [(176.0, 163.0), (242.0, 151.0)] {
                painter.circle_stroke(to_face(cx, cy), 9.2 * sc, Stroke::new(w * 0.9, Color32::WHITE));
                painter.circle_filled(to_face(cx, cy), (3.2 * sc).max(1.1), Color32::WHITE);
            }
        }
        Eyes::DiscoShades => {
            // Sleek neon rectangular disco sunglasses with nose bridge & diagonal sweeping lens glint.
            let sheen_u = (t * 0.95).fract();
            let lenses = [
                (174.0f32, 160.0f32, hex(0x5E8BFF), hex(0xF4ECFF)),
                (243.0f32, 152.0f32, hex(0xC49BFF), hex(0xF396D8)),
            ];
            // Nose bridge connecting the two neon frames
            painter.line_segment(
                [to_face(200.0, 155.0), to_face(217.0, 153.0)],
                Stroke::new((3.4 * sc).max(1.2), hex(0xF4ECFF)),
            );
            for (cx, cy, glow_col, rim_col) in lenses {
                let c = to_face(cx, cy);
                let sz = vec2(52.0 * sc, 29.0 * sc);
                let rect = Rect::from_center_size(c, sz);
                let rad = (7.5 * sc).max(2.2);
                // Outer neon halo + dark glassy lens fill
                painter.rect_stroke(rect.expand(0.7), rad + 0.7, Stroke::new((4.0 * sc).max(1.4), theme::with_alpha(glow_col, 0.38)), StrokeKind::Middle);
                painter.rect_filled(rect, rad, Color32::from_rgba_unmultiplied(8, 12, 36, 232));
                // Subtle diagonal specular reflection gliding smoothly across both lenses
                let gx = rect.left() + rect.width() * (0.15 + 0.72 * sheen_u);
                let glint_a = (sheen_u * PI).sin().clamp(0.0, 1.0) * 0.72;
                if glint_a > 0.08 {
                    let p0 = pos2((gx - rect.width() * 0.14).max(rect.left() + 1.5), rect.bottom() - 1.5);
                    let p1 = pos2((gx + rect.width() * 0.12).min(rect.right() - 1.5), rect.top() + 1.5);
                    painter.line_segment([p0, p1], Stroke::new((3.0 * sc).max(1.1), theme::with_alpha(Color32::WHITE, glint_a)));
                }
                // Crisp glowing neon frame border
                painter.rect_stroke(rect, rad, Stroke::new((2.5 * sc).max(1.05), rim_col), StrokeKind::Middle);
            }
            // Tiny twinkling sparkle at the top-right corner of the right lens
            let sp_a = 0.45 + 0.55 * ((t * 4.5).sin() * 0.5 + 0.5);
            let sc_p = to_face(268.0, 138.0);
            let sr = (4.5 * sc).max(1.4);
            let st_sp = Stroke::new(0.85, theme::with_alpha(Color32::WHITE, sp_a));
            painter.line_segment([sc_p + vec2(-sr, 0.0), sc_p + vec2(sr, 0.0)], st_sp);
            painter.line_segment([sc_p + vec2(0.0, -sr), sc_p + vec2(0.0, sr)], st_sp);
        }
        Eyes::KaraokeOpen => {
            // Bright luminous round karaoke eyes with cute pink iris dot at top-right.
            let ry = (7.4 - 6.6 * blink_amt) * sc;
            let dot_a = (1.0 - blink_amt * 1.6).clamp(0.0, 1.0);
            for (cx, cy) in [(176.0, 162.0), (242.0, 151.0)] {
                let c = to_face(cx, cy);
                paint_ellipse_filled(painter, c, 9.0 * sc, ry * 1.25, theme::with_alpha(Color32::WHITE, 0.24));
                paint_ellipse_filled(painter, c, 6.9 * sc, ry, Color32::WHITE);
                if dot_a > 0.1 {
                    painter.circle_filled(
                        to_face(cx + 2.3, cy - 1.8),
                        (2.4 * sc).max(0.85),
                        theme::with_alpha(hex(0xF396D8), 0.95 * dot_a),
                    );
                }
            }
        }
        Eyes::KaraokeSoul => {
            // Expressive downward-curved closed eyes (`︶ ︶`) while feeling a karaoke ballad note.
            for (x0, y0, x1, y1) in [(166.0, 162.0, 187.0, 161.0), (231.0, 151.0, 252.0, 150.0)] {
                let mut pts = vec![[x0, y0]];
                quad([x0, y0], [(x0 + x1) * 0.5, y0 + 11.5], [x1, y1], 8, &mut pts);
                let scr: Vec<Pos2> = pts.iter().map(|&[x, y]| to_face(x, y)).collect();
                painter.add(egui::Shape::line(scr.clone(), Stroke::new(w * 2.1, theme::with_alpha(hex(0xFFA6D6), 0.28))));
                painter.add(egui::Shape::line(scr, Stroke::new(w * 1.05, Color32::WHITE)));
            }
        }
    }
}

fn paint_mouth(painter: &egui::Painter, to_face: &impl Fn(f32, f32) -> Pos2, sc: f32, mouth: Mouth) {
    let w = (2.4 * sc).max(1.0);
    match mouth {
        Mouth::W => {
            let mut pts = vec![[202.0, 159.0]];
            quad([202.0, 159.0], [205.0, 165.0], [209.0, 160.0], 5, &mut pts);
            quad([209.0, 160.0], [213.0, 165.0], [217.0, 157.0], 5, &mut pts);
            painter.add(egui::Shape::line(pts.iter().map(|&[x, y]| to_face(x, y)).collect(), Stroke::new(w, Color32::WHITE)));
        }
        Mouth::Open => {
            painter.add(egui::Shape::convex_polygon(
                vec![to_face(203.0, 158.0), to_face(217.0, 156.0), to_face(210.0, 166.0)],
                Color32::WHITE,
                Stroke::NONE,
            ));
        }
        Mouth::Sad | Mouth::Grumpy => {
            let col = if mouth == Mouth::Grumpy { hex(0xFFA6D6) } else { hex(0x94B8FF) };
            let mut pts = vec![[203.0, 165.0]];
            quad([203.0, 165.0], [210.0, 158.0], [217.0, 164.0], 6, &mut pts);
            painter.add(egui::Shape::line(pts.iter().map(|&[x, y]| to_face(x, y)).collect(), Stroke::new(w, col)));
        }
        Mouth::Sleep => {
            paint_ellipse_stroke(painter, to_face(210.0, 162.0), 3.0 * sc, 2.2 * sc, Stroke::new(w * 0.85, hex(0xC49BFF)));
        }
        Mouth::Wavy => {
            let pts = [
                to_face(201.0, 161.0),
                to_face(205.0, 158.0),
                to_face(209.0, 161.0),
                to_face(214.0, 163.0),
                to_face(218.0, 159.0),
            ];
            painter.add(egui::Shape::line(pts.to_vec(), Stroke::new(w, hex(0x94B8FF))));
        }
        Mouth::Yawn => {
            paint_ellipse_filled(painter, to_face(210.0, 165.0), 8.0 * sc, 10.2 * sc, hex(0x07091C));
            paint_ellipse_stroke(painter, to_face(210.0, 165.0), 8.0 * sc, 10.2 * sc, Stroke::new(w, Color32::WHITE));
        }
        Mouth::SingO => {
            paint_ellipse_filled(painter, to_face(210.0, 162.0), 4.8 * sc, 6.2 * sc, hex(0x07091C));
            paint_ellipse_stroke(painter, to_face(210.0, 162.0), 4.8 * sc, 6.2 * sc, Stroke::new(w, Color32::WHITE));
        }
        Mouth::KaraokeO => {
            // Luminous rosy-pink singing `O` mouth peeking beside the karaoke mic.
            let c = to_face(207.0, 166.0);
            paint_ellipse_filled(painter, c, 9.2 * sc, 10.6 * sc, theme::with_alpha(hex(0xFFA6D6), 0.30));
            paint_ellipse_filled(painter, c, 6.6 * sc, 7.8 * sc, hex(0xF396D8));
            paint_ellipse_stroke(painter, c, 6.6 * sc, 7.8 * sc, Stroke::new((w * 1.05).max(1.1), Color32::WHITE));
        }
        Mouth::KaraokeSmile => {
            // Joyful open singing `D` smile filled with warm rosy-pink + crisp white outline.
            let mut pts = vec![[199.0, 160.0], [218.0, 158.0]];
            quad([218.0, 158.0], [209.0, 175.0], [199.0, 160.0], 8, &mut pts);
            let scr: Vec<Pos2> = pts.iter().map(|&[x, y]| to_face(x, y)).collect();
            painter.add(egui::Shape::convex_polygon(scr.clone(), hex(0xF396D8), Stroke::NONE));
            painter.add(egui::Shape::closed_line(scr, Stroke::new((w * 1.0).max(1.05), Color32::WHITE)));
        }
        Mouth::Mute => {
            let st = Stroke::new(w, hex(0x94B8FF));
            painter.line_segment([to_face(205.0, 157.0), to_face(214.0, 165.0)], st);
            painter.line_segment([to_face(214.0, 157.0), to_face(205.0, 165.0)], st);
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

        // Volume thresholds: Min <= 10%, Max >= 70%
        assert_eq!(resolve_mood(s, 0.0, 0.10, false, SongVibe::UpbeatParty, 3.0, false, MusicPhase::Climax, 0.8, PartyStyle::Edm, true, false, false, false), Mood::Mute);
        assert_eq!(resolve_mood(s, 0.0, 0.50, true, SongVibe::UpbeatParty, 3.0, false, MusicPhase::Climax, 0.8, PartyStyle::Edm, true, false, false, false), Mood::Mute);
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
            CuteAction::Scratch,
            CuteAction::Knead,
            CuteAction::Wash,
            CuteAction::Stretch,
            CuteAction::Yawn,
            CuteAction::EarTwitch,
            CuteAction::Grumpy,
            CuteAction::Pounce,
            CuteAction::Starstruck,
            CuteAction::Startled,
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
}
