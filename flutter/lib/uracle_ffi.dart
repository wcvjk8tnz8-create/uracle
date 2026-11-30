import 'dart:ffi';
import 'dart:io' show Platform;
import 'package:ffi/ffi.dart';

/// Mirrors `UracleProgressC` in include/uracle.h (3 x u64 + u8 + padding).
final class UracleProgressC extends Struct {
  @Uint64()
  external int downloaded;

  @Uint64()
  external int total;

  @Uint64()
  external int speedBps;

  @Uint8()
  external int stage;
}

final class Progress {
  final int downloaded;
  final int total;
  final int speedBps;
  final int stage;

  const Progress(this.downloaded, this.total, this.speedBps, this.stage);

  double get fraction => total > 0 ? (downloaded / total).clamp(0.0, 1.0) : 0.0;
  String get stageText {
    final labels = const ['探测', '下载中', '合并中', '完成'];
    return labels[stage.clamp(0, 3)];
  }
}

final class ProbeInfo {
  final String suggestedName;
  final bool isHls;
  final String format;
  final String ext;

  const ProbeInfo(this.suggestedName, this.isHls, this.format, this.ext);
}

final class DownloadResult {
  final String path;
  final String format;
  final String ext;
  final String mime;

  const DownloadResult(this.path, this.format, this.ext, this.mime);
}

typedef _DownloadNative = Pointer<Utf8> Function(
  Pointer<Utf8> url,
  Pointer<Utf8> dest,
  Uint32 threads,
  Uint8 overwrite,
  Pointer<NativeFunction<Void Function(UracleProgressC, Pointer<Void>)>> callback,
  Pointer<Void> userdata,
);
typedef _DownloadDart = Pointer<Utf8> Function(
  Pointer<Utf8> url,
  Pointer<Utf8> dest,
  int threads,
  int overwrite,
  Pointer<NativeFunction<Void Function(UracleProgressC, Pointer<Void>)>> callback,
  Pointer<Void> userdata,
);

typedef _InspectNative = Pointer<Utf8> Function(Pointer<Utf8> url);
typedef _InspectDart = Pointer<Utf8> Function(Pointer<Utf8> url);

typedef _DownloadExNative = Pointer<Utf8> Function(
  Pointer<Utf8> url,
  Pointer<Utf8> dest,
  Uint32 threads,
  Uint8 overwrite,
  Pointer<Utf8> optionsJson,
  Pointer<NativeFunction<Void Function(UracleProgressC, Pointer<Void>)>> callback,
  Pointer<Void> userdata,
);
typedef _DownloadExDart = Pointer<Utf8> Function(
  Pointer<Utf8> url,
  Pointer<Utf8> dest,
  int threads,
  int overwrite,
  Pointer<Utf8> optionsJson,
  Pointer<NativeFunction<Void Function(UracleProgressC, Pointer<Void>)>> callback,
  Pointer<Void> userdata,
);

typedef _InspectExNative = Pointer<Utf8> Function(
    Pointer<Utf8> url, Pointer<Utf8> optionsJson);
typedef _InspectExDart = Pointer<Utf8> Function(
    Pointer<Utf8> url, Pointer<Utf8> optionsJson);

typedef _FreeNative = Void Function(Pointer<Utf8> s);
typedef _FreeDart = void Function(Pointer<Utf8> s);

typedef _ProgressNative = Uint8 Function(Pointer<UracleProgressC> out);
typedef _ProgressDart = int Function(Pointer<UracleProgressC> out);

typedef _CancelNative = Void Function();
typedef _CancelDart = void Function();

typedef _VersionNative = Pointer<Utf8> Function();
typedef _VersionDart = Pointer<Utf8> Function();

/// Direct dart:ffi binding. No platform channels, no Kotlin/Swift bridge code.
///
/// iOS links the static library into the Runner executable, so symbols live
/// in `DynamicLibrary.process()`. Android ships liburacle_ffi.so inside the APK.
class UracleFfi {
  UracleFfi._() {
    final lib = Platform.isIOS
        ? _openIos()
        : (Platform.isMacOS
            ? DynamicLibrary.process()
            : DynamicLibrary.open(_soName));
    _download = lib.lookupFunction<_DownloadNative, _DownloadDart>('uracle_download');
    _downloadEx = lib.lookupFunction<_DownloadExNative, _DownloadExDart>('uracle_download_ex');
    _inspect = lib.lookupFunction<_InspectNative, _InspectDart>('uracle_inspect');
    _inspectEx = lib.lookupFunction<_InspectExNative, _InspectExDart>('uracle_inspect_ex');
    _free = lib.lookupFunction<_FreeNative, _FreeDart>('uracle_free_string');
    _progress = lib.lookupFunction<_ProgressNative, _ProgressDart>('uracle_progress');
    _cancel = lib.lookupFunction<_CancelNative, _CancelDart>('uracle_request_cancel');
    _version = lib.lookupFunction<_VersionNative, _VersionDart>('uracle_version');
  }

  static final UracleFfi instance = UracleFfi._();

  /// iOS: prefer the process symbol table (static archive linked into Runner),
  /// but fall back to the Flutter AOT framework if the linker placed it there.
  static DynamicLibrary _openIos() {
    const names = [
      'UracleCore.framework/UracleCore',
      'Frameworks/UracleCore.framework/UracleCore',
      'App.framework/App',
      'Frameworks/App.framework/App',
    ];
    for (final name in names) {
      try {
        final lib = DynamicLibrary.open(name);
        if (lib.providesSymbol('uracle_version')) return lib;
      } catch (_) {
        // try next candidate
      }
    }
    try {
      final p = DynamicLibrary.process();
      if (p.providesSymbol('uracle_version')) return p;
    } catch (_) {
      // fall through
    }
    throw StateError(
      'Rust core not linked: uracle_version symbol not found. '
      'Check UracleCore.xcframework / -force_load in the iOS Podfile.',
    );
  }

  static String get _soName {
    if (Platform.isAndroid) return 'liburacle_ffi.so';
    if (Platform.isLinux) return 'liburacle_ffi.so';
    if (Platform.isWindows) return 'uracle_ffi.dll';
    return 'liburacle_ffi.dylib';
  }

  late final _DownloadDart _download;
  late final _DownloadExDart _downloadEx;
  late final _InspectDart _inspect;
  late final _InspectExDart _inspectEx;
  late final _FreeDart _free;
  late final _ProgressDart _progress;
  late final _CancelDart _cancel;
  late final _VersionDart _version;

  String get version =>
      _version().cast<Utf8>().toDartString();

  String _take(Pointer<Utf8> raw) {
    if (raw == nullptr) return '{"ok":false,"error":"native returned null"}';
    try {
      return raw.cast<Utf8>().toDartString();
    } finally {
      _free(raw);
    }
  }

  /// No callback: progress is polled via [progress] instead.
  String downloadSync(String url, String dest, int threads) {
    final u = url.toNativeUtf8();
    final d = dest.toNativeUtf8();
    try {
      return _take(_download(
        u,
        d,
        threads,
        1,
        nullptr,
        nullptr,
      ));
    } finally {
      calloc.free(u);
      calloc.free(d);
    }
  }

  /// [optionsJson] may contain {"cookie":"...","po_token":"...","headers":{...}}.
  String downloadExSync(
      String url, String dest, int threads, String optionsJson) {
    final u = url.toNativeUtf8();
    final d = dest.toNativeUtf8();
    final o = optionsJson.toNativeUtf8();
    try {
      return _take(_downloadEx(u, d, threads, 1, o, nullptr, nullptr));
    } finally {
      calloc.free(u);
      calloc.free(d);
      calloc.free(o);
    }
  }

  String inspectExSync(String url, String optionsJson) {
    final u = url.toNativeUtf8();
    final o = optionsJson.toNativeUtf8();
    try {
      return _take(_inspectEx(u, o));
    } finally {
      calloc.free(u);
      calloc.free(o);
    }
  }

  String inspectSync(String url) {
    final u = url.toNativeUtf8();
    try {
      return _take(_inspect(u));
    } finally {
      calloc.free(u);
    }
  }

  Progress progress() {
    final out = calloc<UracleProgressC>();
    try {
      _progress(out);
      return Progress(
        out.ref.downloaded,
        out.ref.total,
        out.ref.speedBps,
        out.ref.stage,
      );
    } finally {
      calloc.free(out);
    }
  }

  void cancel() => _cancel();
}
