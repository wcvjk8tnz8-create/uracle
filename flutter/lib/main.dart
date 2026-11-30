import 'dart:async';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:open_file/open_file.dart';

import 'player_screen.dart';
import 'task.dart';
import 'uracle_ffi.dart';

void main() => runApp(const UracleApp());

class UracleApp extends StatelessWidget {
  const UracleApp({super.key});

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'Uracle',
      debugShowCheckedModeBanner: false,
      theme: ThemeData(
        colorSchemeSeed: const Color(0xFFF5B301),
        useMaterial3: true,
        brightness: Brightness.light,
      ),
      darkTheme: ThemeData(
        colorSchemeSeed: const Color(0xFFF5B301),
        useMaterial3: true,
        brightness: Brightness.dark,
      ),
      home: const HomePage(),
    );
  }
}

class HomePage extends StatefulWidget {
  const HomePage({super.key});

  @override
  State<HomePage> createState() => _HomePageState();
}

class _HomePageState extends State<HomePage> {
  final _link = TextEditingController();
  final _name = TextEditingController();
  double _threads = 12;
  String _probe = '贴上任意链接（含 YouTube 页面），自动带出文件名与真实格式';
  bool _inspecting = false;
  bool _busy = false;
  String _message =
      '全能下载器：直链、图片、文档、音频、压缩包、HLS、YouTube 页面。'
      '视频一律重封装为标准 MP4；其他文件按内容自动补上正确扩展名。'
      '若贴的是网页，会明确提示而不是存成 .txt。';

  final List<DownloadTask> _tasks = [];
  DownloadTask? _active;
  Timer? _poll;
  List<SavedFile> _files = [];

  @override
  void initState() {
    super.initState();
    _refreshFiles();
  }

  @override
  void dispose() {
    _poll?.cancel();
    _link.dispose();
    _name.dispose();
    super.dispose();
  }

  // ------------------------------------------------------------ probe
  Future<void> _probeLink(String value) async {
    final uri = Uri.tryParse(value);
    if (uri == null || !uri.hasScheme || !uri.scheme.startsWith('http')) return;
    setState(() => _inspecting = true);
    try {
      final raw = await runInspect(value);
      final j = decode(raw);
      if (!mounted) return;
      if (j['ok'] == true) {
        _name.text = j['suggested_name'] as String? ?? 'uracle-download';
        final note = j['note'] as String?;
        setState(() {
          _probe = note ??
              ((j['hls'] == true)
                  ? 'HLS 串流 · 分片将重封装为标准 MP4'
                  : '识别为 ${j['format'] ?? '未知'} · 下载后会按内容校正扩展名');
        });
      } else {
        setState(() => _probe = '无法探测，仍可手填文件名');
        if (_name.text.isEmpty) _name.text = 'uracle-download';
      }
    } finally {
      if (mounted) setState(() => _inspecting = false);
    }
  }

  // ------------------------------------------------------------ download
  Future<void> _start() async {
    if (_busy) return;
    final url = _link.text.trim();
    if (url.isEmpty) {
      setState(() => _message = '请输入网址');
      return;
    }
    // No forced extension: the Rust core sniffs the downloaded bytes and
    // picks the real one. Forcing ".mp4" is exactly what used to produce
    // files that AVFoundation refused to open.
    var name = _name.text.trim();
    if (name.isEmpty) name = 'uracle-download';
    final dir = await downloadsDir();
    final dest = '${dir.path}/$name';

    final task = DownloadTask(url, name);
    setState(() {
      _tasks.insert(0, task);
      _active = task;
      _busy = true;
      _message = '准备中…';
    });

    _poll?.cancel();
    _poll = Timer.periodic(const Duration(milliseconds: 200), (_) {
      final p = UracleFfi.instance.progress();
      if (!mounted || _active != task) return;
      setState(() {
        task.fraction = p.fraction;
        task.speedBps = p.speedBps;
        task.state = p.stageText;
      });
    });

    final raw = await runDownload(url, dest, _threads.round());
    _poll?.cancel();
    _poll = null;
    final j = decode(raw);
    if (!mounted) return;
    setState(() {
      _busy = false;
      _active = null;
      if (j['ok'] == true) {
        final path = j['path'] as String? ?? dest;
        final saved = SavedFile(File(path));
        task.done = true;
        task.fraction = 1;
        task.speedBps = 0;
        task.format = j['format'] as String? ?? saved.formatLabel;
        task.state = '完成 · ${saved.name} (${saved.formatLabel})';
        final warn = j['warning'] as String?;
        _message = warn != null
            ? '已保存：$path  [${task.format}]\n⚠️ $warn'
            : '已保存：$path  [${task.format}]';
      } else {
        task.state = '失败：${j['error'] ?? '未知错误'}';
        _message = '失败：${j['error'] ?? '未知错误'}';
      }
    });
    await _refreshFiles();
  }

  // ------------------------------------------------------------ files
  Future<void> _refreshFiles() async {
    final dir = await downloadsDir();
    final list = dir
        .listSync()
        .whereType<File>()
        .where((f) => !f.uri.pathSegments.last.startsWith('.'))
        .map(SavedFile.new)
        .toList()
      ..sort((a, b) => b.file.statSync().modified.compareTo(a.file.statSync().modified));
    if (mounted) setState(() => _files = list);
  }

  Future<void> _delete(SavedFile f) async {
    await f.file.delete();
    await _refreshFiles();
  }

  Future<void> _open(SavedFile f) async {
    if (f.playable) {
      if (!mounted) return;
      await Navigator.of(context).push(
        MaterialPageRoute(builder: (_) => PlayerScreen(file: f)),
      );
      return;
    }
    final result = await OpenFile.open(f.file.path);
    if (!mounted) return;
    if (result.type != ResultType.done) {
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text('无法用系统应用打开：${result.message}')),
      );
    }
  }

  // ------------------------------------------------------------ ui
  @override
  Widget build(BuildContext context) {
    return DefaultTabController(
      length: 2,
      child: Scaffold(
        appBar: AppBar(
          title: const Text('Uracle · 全能下载器'),
          actions: [
            IconButton(
              icon: const Icon(Icons.refresh),
              onPressed: _refreshFiles,
              tooltip: '刷新文件库',
            ),
          ],
          bottom: const TabBar(tabs: [
            Tab(icon: Icon(Icons.add_circle_outline), text: '新建任务'),
            Tab(icon: Icon(Icons.folder_open), text: '文件库'),
          ]),
        ),
        body: TabBarView(children: [_newTaskTab(), _libraryTab()]),
      ),
    );
  }

  Widget _newTaskTab() {
    return ListView(
      padding: const EdgeInsets.all(16),
      children: [
        Card(
          child: Padding(
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text('Rust 引擎 · 并行分段 · 内容嗅探 · 视频强制标准 MP4',
                    style: Theme.of(context).textTheme.bodySmall),
                const SizedBox(height: 12),
                TextField(
                  controller: _link,
                  keyboardType: TextInputType.url,
                  autocorrect: false,
                  decoration: const InputDecoration(
                    labelText: '任意 HTTP / HTTPS 链接',
                    hintText: 'https://youtu.be/… 或 https://example.com/file.zip',
                    border: OutlineInputBorder(),
                  ),
                  onChanged: (v) {
                    Future.delayed(const Duration(milliseconds: 400), () {
                      if (_link.text == v) _probeLink(v);
                    });
                  },
                ),
                const SizedBox(height: 8),
                Row(children: [
                  if (_inspecting)
                    const SizedBox(
                        width: 14, height: 14, child: CircularProgressIndicator(strokeWidth: 2)),
                  if (_inspecting) const SizedBox(width: 8),
                  Expanded(
                      child: Text(_probe,
                          style: Theme.of(context).textTheme.bodySmall)),
                ]),
                const SizedBox(height: 12),
                TextField(
                  controller: _name,
                  autocorrect: false,
                  decoration: const InputDecoration(
                    labelText: '文件名（可留空，按内容自动补扩展名）',
                    border: OutlineInputBorder(),
                  ),
                ),
                const SizedBox(height: 12),
                Row(children: [
                  Text('并行连接  ${_threads.round()}'),
                  Expanded(
                    child: Slider(
                      value: _threads,
                      min: 1,
                      max: 32,
                      divisions: 31,
                      onChanged: (v) => setState(() => _threads = v),
                    ),
                  ),
                ]),
                const SizedBox(height: 8),
                Row(children: [
                  FilledButton.icon(
                    onPressed: _busy ? null : _start,
                    icon: const Icon(Icons.download),
                    label: Text(_busy ? '下载中…' : '开始下载'),
                  ),
                  const SizedBox(width: 8),
                  OutlinedButton(
                    onPressed: _busy ? () => UracleFfi.instance.cancel() : null,
                    child: const Text('取消'),
                  ),
                ]),
              ],
            ),
          ),
        ),
        const SizedBox(height: 12),
        Text(_message, style: Theme.of(context).textTheme.bodySmall),
        const SizedBox(height: 12),
        ..._tasks.map(_taskCard),
      ],
    );
  }

  Widget _taskCard(DownloadTask t) {
    return Card(
      margin: const EdgeInsets.only(bottom: 8),
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(children: [
              Expanded(child: Text(t.name, overflow: TextOverflow.ellipsis)),
              Chip(label: Text(t.format), visualDensity: VisualDensity.compact),
            ]),
            const SizedBox(height: 8),
            LinearProgressIndicator(value: t.fraction),
            const SizedBox(height: 6),
            Row(children: [
              Expanded(
                  child: Text(t.state,
                      overflow: TextOverflow.ellipsis,
                      style: Theme.of(context).textTheme.bodySmall)),
              Text('${(t.speedBps / 1048576).toStringAsFixed(1)} MB/s',
                  style: Theme.of(context).textTheme.bodySmall),
            ]),
          ],
        ),
      ),
    );
  }

  Widget _libraryTab() {
    if (_files.isEmpty) {
      return const Center(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(Icons.folder_open, size: 56, color: Colors.grey),
            SizedBox(height: 12),
            Text('还没有文件'),
          ],
        ),
      );
    }
    return ListView.separated(
      itemCount: _files.length,
      separatorBuilder: (_, __) => const Divider(height: 1),
      itemBuilder: (_, i) {
        final f = _files[i];
        return ListTile(
          leading: Icon(f.icon,
              color: f.playable
                  ? Theme.of(context).colorScheme.primary
                  : Theme.of(context).colorScheme.secondary),
          title: Text(f.name, overflow: TextOverflow.ellipsis),
          subtitle: Text('${f.kindLabel} · ${f.formatLabel} · ${f.sizeLabel}'
              '${f.playable ? '' : ' · 点按用系统打开'}'),
          trailing: IconButton(
            icon: const Icon(Icons.delete_outline),
            onPressed: () => _delete(f),
          ),
          onTap: () => _open(f),
        );
      },
    );
  }
}
