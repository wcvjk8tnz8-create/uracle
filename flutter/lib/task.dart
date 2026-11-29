import 'dart:convert';
import 'dart:io';
import 'dart:isolate';

import 'package:path_provider/path_provider.dart';

import 'uracle_ffi.dart';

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
  String get ext => name.split('.').last.toLowerCase();
  int get size => file.existsSync() ? file.lengthSync() : 0;

  String get formatLabel {
    switch (ext) {
      case 'mp4': return 'MP4';
      case 'mov': return 'MOV';
      case 'm4v': return 'M4V';
      case 'webm': return 'WebM';
      case 'mkv': return 'MKV';
      case 'ts': return 'MPEG-TS';
      case 'mp3': return 'MP3';
      case 'm4a': return 'M4A';
      default: return ext.isEmpty ? 'Unknown' : ext.toUpperCase();
    }
  }

  bool get playable => const ['mp4', 'mov', 'm4v'].contains(ext);
}

/// Runs the blocking native call on a background isolate so the UI stays 60fps.
Future<String> runDownload(String url, String dest, int threads) =>
    Isolate.run(() => UracleFfi.instance.downloadSync(url, dest, threads));

Future<String> runInspect(String url) =>
    Isolate.run(() => UracleFfi.instance.inspectSync(url));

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
