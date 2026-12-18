# Muziz

**Muziz** là ứng dụng nghe nhạc native siêu mượt cho **macOS** và **Linux** viết bằng Rust, với giao diện Liquid Glass, nền động ánh xạ màu ảnh bìa, nâng cấp âm thanh thời gian thực **AI Sound**, **Spatial Audio**, lời bài hát đồng bộ từng âm tiết và linh vật tương tác **Mochi**.

[![Latest Release](https://img.shields.io/github/v/release/jungchanwan96-gif/muziz?label=Download%20Muziz&style=for-the-badge)](https://github.com/jungchanwan96-gif/muziz/releases/latest)
[![License: GPL-3.0](https://img.shields.io/badge/License-GPL--3.0-blue.svg?style=for-the-badge)](LICENSE)

---

## Tính năng nổi bật

- **Native Rust Performance**: Khởi động tức thì, tối ưu pin và tản nhiệt cho macOS (chia sẻ pyramid kính mờ 1/4 độ phân giải, tự nghỉ khi ẩn cửa sổ).
- **Liquid Glass & Dynamic Background**: Giao diện kính mờ mềm mại với bảng màu tự động ánh xạ từ ảnh bìa đang phát.
- **AI Sound & Spatial Audio**: Tái tạo chi tiết âm thanh thời gian thực (Parametric EQ động, DSEE Harmonic Exciter, M/S Soundstage, True-Peak Limiter) và âm thanh không gian 3D.
- **Đa nguồn tìm kiếm & Khám phá**: Tổng hợp kết quả ưu tiên thông minh, gợi ý cá nhân hóa và bảng xếp hạng xu hướng.
- **Linh vật Mochi thông minh**: Tự nhận diện thể loại & BPM bài hát (Disco, EDM, DJ, Ballad buồn, Chill...) kèm biểu cảm mượt mà và bong bóng thoại theo ngữ cảnh (có thể bật/tắt trong *Cài đặt › Giao diện*).
- **Tự động cập nhật (Auto-Update)**: Tự động kiểm tra bản mới trên GitHub Releases, tải nền có xác thực SHA-256 và cập nhật chỉ với 1 cú bấm.

---

## Tải xuống & Cài đặt (macOS)

1. Mở trang [**Releases mới nhất**](https://github.com/jungchanwan96-gif/muziz/releases/latest) và tải file `.dmg` phù hợp với máy Mac của bạn:
   - **Apple Silicon (M1 / M2 / M3 / M4)**: `Muziz-<version>-macos-aarch64.dmg`
   - **Intel Mac**: `Muziz-<version>-macos-x86_64.dmg`
2. Mở file `.dmg` và kéo **Muziz.app** vào thư mục **Applications**.
3. **Mở lần đầu (bỏ cảnh báo macOS Gatekeeper)**:
   Vì ứng dụng phát hành miễn phí mã nguồn mở chưa qua Apple Developer Notarization, ở lần mở đầu tiên macOS có thể hiện cảnh báo *"Muziz is damaged"* hoặc *"Unverified developer"*. Hãy mở **Terminal** và chạy đúng 1 dòng lệnh sau:

   ```bash
   xattr -cr /Applications/Muziz.app
   ```

   Sau đó mở **Muziz** bình thường từ Applications / Spotlight!

---

## Tải xuống & Cài đặt (Linux `x86_64`)

Chọn 1 trong các gói cài đặt phù hợp với bản phân phối Linux của bạn tại [**Releases mới nhất**](https://github.com/jungchanwan96-gif/muziz/releases/latest):

- **AppImage (chạy ngay trên hầu hết mọi distro, tự động cập nhật)**:
  ```bash
  chmod +x Muziz-<version>-linux-x86_64.AppImage
  ./Muziz-<version>-linux-x86_64.AppImage
  ```
- **Ubuntu / Debian / Mint / Pop!_OS (`.deb`)**:
  ```bash
  sudo apt install ./muziz_<version>_amd64.deb
  ```
- **Fedora / openSUSE (`.rpm`)**:
  ```bash
  sudo dnf install ./muziz-<version>-1.x86_64.rpm
  ```
- **Cài nhanh qua script (tự động cài thư viện cần thiết & tự động cập nhật)**:
  ```bash
  curl -fsSL https://raw.githubusercontent.com/jungchanwan96-gif/muziz/main/linux/install.sh | sh
  ```
- **Portable (`.tar.gz`)**: giải nén `Muziz-portable-<version>-linux-x86_64.tar.gz` và chạy `./muziz` (lưu toàn bộ dữ liệu ngay trong thư mục `data` bên cạnh).

---

## Cập nhật lên phiên bản mới

Muziz tự động kiểm tra bản cập nhật mới mỗi khi khởi động, hoặc bạn có thể kiểm tra thủ công tại **Cài đặt › Giới thiệu › Kiểm tra cập nhật**. Khi tải xong, chỉ cần bấm **Khởi động lại để cập nhật** — ứng dụng sẽ tự thay thế bản mới mà giữ nguyên toàn bộ cài đặt, tài khoản và thư viện của bạn.

---

## Phát hành bản mới (dành cho nhà phát triển)

Mỗi bản phát hành mới cần tăng số phiên bản theo chuẩn SemVer (`v1.0.0` → `v1.0.1` cho bản vá lỗi, `v1.1.0` cho tính năng mới, `v2.0.0` cho thay đổi lớn) để người dùng đang dùng bản cũ tự động nhận cập nhật.

Chỉ cần tăng `version` trong `Cargo.toml`, commit và đẩy tag mới — GitHub Actions sẽ tự động build cho cả **macOS (Apple Silicon & Intel)** và **Linux (AppImage, `.deb`, `.rpm`, `.tar.gz`)** rồi xuất bản lên GitHub Releases:

```bash
git tag v1.0.1
git push origin main v1.0.1
```

---

## Giấy phép & Ghi công

Muziz được phát triển dựa trên mã nguồn mở [**ytm-rs**](https://github.com/grapedjuice/ytm-rs) và tiếp tục được phân phối theo giấy phép [**GNU General Public License v3.0 (GPL-3.0)**](LICENSE).
