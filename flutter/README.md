# Flutter app — 全能下载器

一套 Dart 代码覆盖 **iOS / iPadOS / Android / Linux / macOS / Windows**。
没有 Kotlin 或 Swift UI 代码：`dart:ffi` 直接调 Rust 的 C ABI。

```
lib/main.dart          任务面板 + 进度 + 文件库（按类型分类）
lib/player_screen.dart video_player 播放 MP4/MOV/M4V
lib/uracle_ffi.dart     dart:ffi 绑定 + 进度轮询
lib/task.dart           模型 + Isolate + 文件类型/格式标签
```

非视频文件通过 `open_file` 交给系统应用打开。

## 内容决定格式

界面**不再强制 `.mp4`**。Rust 核心在下载结束后嗅探字节：视频容器一律
重封装成标准 MP4，其他文件按魔数补上真实扩展名（PNG/PDF/ZIP/MP3…）。
这是修复 iOS `OSStatus -12848` 的关键。

## 为什么用轮询而不是回调

`dart:ffi` 回调必须在进入 Dart 的线程上执行，而 Rust 从 Tokio worker
线程上报进度会崩 isolate。Rust 维护一份 mutex 保护的
`UracleProgressC` 快照（`uracle_progress`），Dart 每 200 ms 轮询；
阻塞的 `uracle_download` 跑在 `Isolate.run`。

## 原生库加载

| 平台 | 方式 |
|---|---|
| iOS / iPadOS | `DynamicLibrary.open('UracleCore.framework/UracleCore')`，Rust 静态库被 `-force_load` 成动态 framework |
| Android | `DynamicLibrary.open('liburacle_ffi.so')`（jniLibs） |
| 桌面 | bundle 旁的动态库 |

## Bundle id

`--org dev.uracle --project-name uracle` 会生成 `dev.uracle.uracle`，
构建脚本把它显式改成 **`dev.uracle.app`**，CI 会断言。

## 构建

```bash
# iOS (macOS + Xcode)
bash scripts/prepare_flutter_ios.sh   # 需 ios/native/UracleCore.xcframework
cd flutter && flutter pub get && flutter build ipa --no-codesign

# Android (NDK + JDK 17)
bash scripts/prepare_flutter_android.sh
URACLE_JNI_DIR=$PWD/flutter/android/app/src/main/jniLibs \
  bash scripts/build_android_libs.sh
cd flutter && flutter pub get && flutter build apk --debug

# Desktop
bash scripts/prepare_flutter_linux.sh
cd flutter && flutter build linux --debug
```

`flutter create` 在构建时才生成平台外壳，所以这里只放可移植源码。
