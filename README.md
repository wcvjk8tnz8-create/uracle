# Uracle

**全能下载器**：一个 Rust 核心 + 一套 Flutter UI。任意 HTTP/HTTPS 直链、
图片、文档、音频、压缩包、HLS 影片都能下；视频一律落成**标准 MP4**。

```
  Flutter (iOS/iPadOS/Android/desktop)   uracle-cli (desktop)
        │ dart:ffi (no platform channels)      │
        └──────────────┬──────────────────────┘
                       ▼
        uracle-ffi  (C ABI + JNI + progress snapshot)
                       ▼
        uracle-core (tokio + reqwest + 内容嗅探 + 纯 Rust MP4 重封装)
```

## 为什么之前 `.mp4` 还是播不了

截图里的 `OSStatus -12848 / This media may be damaged` 不是「没加后缀」，
而是**后缀骗人**：旧版把 HLS 分片直接拼起来（TS 或 fragmented MP4），
或者服务器说 `video/mp4` 却真的发来 MPEG-TS，而引擎只在 HEAD 探测恰好
返回 `video/mp2t` 时才重封装。于是 AVFoundation 拿到一个叫 `.mp4` 的
TS/fMP4 字节流，打开阶段就拒绝。

现在 **`container.rs` 在每次下载完成后嗅探真实字节**，不看 URL、不看
请求的文件名、也不信 Content-Type：

| 实际内容 | 处理 | 落盘 |
|---|---|---|
| MPEG-TS / M2TS 同步字节 | 纯 Rust 重封装 | `.mp4` |
| fragmented MP4（`init` + `moof/mdat`） | 重写 sample table、丢弃 `mvex` | `.mp4` |
| 普通 MP4 / MOV / WebM / MKV | 原样 | 真实扩展名 |
| PNG / JPEG / PDF / ZIP / MP3 / FLAC / 文本 … | 原样 | 按魔数补扩展名 |
| HTML 网页 | 原样保存为 `.html` | 附带「这是网页不是影片」警告，不再骗成 `.txt` |

重封装产物还会经过 `validate_mp4()` 严格校验（每个 box 长度、`stco`
偏移是否落在 mdat 内、`stsz`/`stts` 与 `mdhd.duration` 是否一致、AVCC
长度前缀、第一个 sync sample），CI 里再用 **ffprobe** 真实解析一次。

### 重封装修掉的容器 bug

* PES 按 `PES_packet_length` 截断，TS 尾部 `0xff` 填充不再被当成
  AAC 帧或 H.264 垃圾数据
* SPS/PPS 只放 `avcC`，AUD 从样本里剔除
* 没有 IDR 时首帧强制标 sync 并补 in-band 参数集
* 分辨率从 SPS 解析，不再硬编码 1920×1080
* fMP4 的 `trun.data_offset` 按 **有符号 i32** 相对 `moof` 解析

不转码、不依赖 ffmpeg 二进制、不新增 crate 依赖。DRM / 加密流 / 直播 /
HEVC TS 会明确报错，而不是丢一个坏文件。

## 全能下载器能做什么

* 任意直链，最多 32 条并行 Range 分段，断点续传
* HLS VOD（TS 或 fMP4 分片）并行抓取
* 文件库按 视频 / 音频 / 图片 / 文档 / 压缩包 分类
* 视频用内置播放器；其他类型交给系统应用打开
* 探测链接自动带出文件名和格式；下载后按内容校正扩展名

### YouTube 页面链接

贴 `youtu.be/ID` 或 `youtube.com/watch?v=ID` 时，页面本身是 HTML，不是影片。
新版会解析公开的 `ytInitialPlayerResponse`，优先取**含音轨的 progressive
MP4 直链**（一般 360p/720p），没有则退回 HLS 并提示可能无独立音轨。

明确不支持：需要 `signatureCipher` 解密的地址（不含 JS 引擎）、
DRM / 加密流、直播、登录 / 年龄 / 地区限制（不做鉴权绕过）、
分离音视频轨的 DASH 合并。这些都会**明确报错**，不会丢一个坏档案。
失败时请贴 `googlevideo.com` 的真实媒体直链，或用 yt-dlp 导出后粘贴。

不做：BT / 磁力、DRM、直播、需要登录或绕过鉴权的站点。

## Bundle / application id

`flutter create --org dev.uracle --project-name uracle` 会把两者拼成
`dev.uracle.uracle`。产品在 `scripts/prepare_flutter_*` 里显式改成
**`dev.uracle.app`**（iOS `PRODUCT_BUNDLE_IDENTIFIER`、Android
`applicationId`），CI 会从 IPA 的 `Info.plist` 断言这个值。

## 产物

每次 push 到 `main` 由 CI 产出：

| Artifact | 内容 |
|---|---|
| `uracle-ios-unsigned-ipa` | Flutter iOS/iPadOS IPA（未签名） |
| `uracle-android-apk` | Flutter Android debug APK |
| `uracle-cli-*` | Rust CLI（Ubuntu / macOS / Windows） |

`binaries` 分支永久直连：
[IPA](https://raw.githubusercontent.com/wcvjk8tnz8-create/uracle/binaries/dist/Uracle-unsigned.ipa) ·
[APK](https://raw.githubusercontent.com/wcvjk8tnz8-create/uracle/binaries/dist/uracle-android-debug.apk)

IPA 未签名，需 AltStore / Sideloadly / 开发者账号重签后才能装真机。

## 本地构建

```bash
cargo test -p uracle-core
cargo run -p uracle-core --example make_sample -- /tmp/sample.mp4
ffprobe /tmp/sample.mp4

cargo build --release -p uracle-cli
./target/release/uracle "https://example.com/v.m3u8" -o v.mp4 -t 16

# 见 flutter/README.md
```

## 目录

| 路径 | 内容 |
|---|---|
| `crates/uracle-core` | 引擎、HLS、格式探测、**内容嗅探**、**MP4 重封装** |
| `crates/uracle-ffi` | C ABI + JNI + `uracle_progress` |
| `crates/uracle-cli` | 桌面 CLI |
| `flutter/` | 一套 Dart 代码覆盖所有平台 |
| `scripts/` | XCFramework / .so / Flutter 外壳构建 |
| `include/` | `uracle.h` |

## License

MIT for the code. Artwork excluded — see [NOTICE.md](NOTICE.md).
