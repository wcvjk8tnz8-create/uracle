import 'dart:convert';
import 'dart:io';
import 'dart:isolate';

import 'package:flutter/material.dart';
import 'package:path_provider/path_provider.dart';

import 'uracle_ffi.dart';

enum FileKind { video, audio, image, document, archive, other }

class DownloadTask {
  final String id = DateTime.now().microsecondsSinceEpoch.toString();
  final String url;
  final String name;
  String format = '…';
  String state = '准备中';
  double fraction = 0;
  int speedBps = 0;
  bool done = false;

  DownloadTask(this.url, this.name);
}

class SavedFile {
  final File file;

  SavedFile(this.file);

  String get name => file.uri.pathSegments.last;
  String get ext => name.contains('.') ? name.split('.').last.toLowerCase() : '';
  int get size => file.existsSync() ? file.lengthSync() : 0;

  FileKind get kind {
    switch (ext) {
      case 'mp4':
      case 'mov':
      case 'm4v':
      case 'webm':
      case 'mkv':
      case 'ts':
      case '3gp':
        return FileKind.video;
      case 'mp3':
      case 'm4a':
      case 'aac':
      case 'wav':
      case 'flac':
      case 'ogg':
        return FileKind.audio;
      case 'png':
      case 'jpg':
      case 'jpeg':
      case 'gif':
      case 'webp':
        return FileKind.image;
      case 'pdf':
      case 'html':
      case 'htm':
      case 'txt':
      case 'md':
      case 'json':
      case 'csv':
      case 'html':
        return FileKind.document;
      case 'zip':
      case 'gz':
      case '7z':
      case 'rar':
      case 'apk':
        return FileKind.archive;
      default:
        return FileKind.other;
    }
  }

  bool get playable => const ['mp4', 'mov', 'm4v'].contains(ext);

  IconData get icon {
    switch (kind) {
      case FileKind.video: return Icons.play_circle_fill;
      case FileKind.audio: return Icons.audiotrack;
      case FileKind.image: return Icons.image;
      case FileKind.document: return Icons.description;
      case FileKind.archive: return Icons.folder_zip;
      case FileKind.other: return Icons.insert_drive_file;
    }
  }

  String get kindLabel {
    switch (kind) {
      case FileKind.video: return '视频';
      case FileKind.audio: return '音频';
      case FileKind.image: return '图片';
      case FileKind.document: return '文档';
      case FileKind.archive: return '压缩包';
      case FileKind.other: return '其他';
    }
  }

  String get formatLabel {
    const labels = {
      'mp4': 'MP4 视频', 'mov': 'QuickTime', 'm4v': 'M4V',
      'webm': 'WebM', 'mkv': 'Matroska', 'ts': 'MPEG-TS', '3gp': '3GP',
      'mp3': 'MP3', 'm4a': 'M4A', 'aac': 'AAC', 'wav': 'WAV',
      'flac': 'FLAC', 'ogg': 'Ogg',
      'png': 'PNG', 'jpg': 'JPEG', 'jpeg': 'JPEG', 'gif': 'GIF', 'webp': 'WebP',
      'pdf': 'PDF', 'html': 'HTML 网页', 'htm': 'HTML 网页',
      'txt': '文本', 'md': 'Markdown', 'json': 'JSON',
      'zip': 'ZIP', 'gz': 'GZIP', '7z': '7-Zip', 'rar': 'RAR', 'apk': 'APK',
      'bin': '二进制',
    };
    return labels[ext] ?? (ext.isEmpty ? '未知格式' : ext.toUpperCase());
  }

  String get sizeLabel {
    final mb = size / 1048576.0;
    return mb >= 1 ? '${mb.toStringAsFixed(2)} MB' : '${(size / 1024).toStringAsFixed(1)} KB';
  }
}

/// Runs the blocking native call on a background isolate so the UI stays 60fps.
Future<String> runDownload(
        String url, String dest, int threads, String optionsJson) =>
    Isolate.run(() =>
        UracleFfi.instance.downloadExSync(url, dest, threads, optionsJson));

Future<String> runInspect(String url, String optionsJson) =>
    Isolate.run(() => UracleFfi.instance.inspectExSync(url, optionsJson));

Future<Directory> downloadsDir() async {
  final dir = await getApplicationDocumentsDirectory();
  final out = Directory('${dir.path}/Uracle');
  if (!out.existsSync()) out.createSync(recursive: true);
  return out;
}

Map<String, dynamic> decode(String raw) {
  try {
    return jsonDecode(raw) as Map<String, dynamic>;
  } catch (_) {
    return {'ok': false, 'error': raw};
  }
}
