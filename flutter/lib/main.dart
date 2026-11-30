import 'dart:async';
import 'dart:convert';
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
  final _cookie = TextEditingController();
  final _poToken = TextEditingController();
  bool _advanced = false;
  double _threads = 12;
  String _probe = '贴上任意链接（含 YouTube 页面），自动带出文件名与真实格式';
  bool _inspecting = false;
  bool _busy = false;
  String _message =
      '全能下载器：直链、图片、文档、音频、压缩包、HLS、YouTube 页面。'
      '视频一律落成标准 MP4，DASH 分离音轨会本地合併。'
      'YouTube 目前会拦匿名请求，请在「高级设置」填入你自己浏览器的 Cookie；'
      '桌面版可用 uracle --ytdlp 一键解析。';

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
    _cookie.dispose();
    _poToken.dispose();
    super.dispose();
  }

  String _optionsJson() {
    final m = <String, dynamic>{};
    final c = _cookie.text.trim();
    final p = _poToken.text.trim();
    if (c.isNotEmpty) m['cookie'] = c;
    if (p.isNotEmpty) m['po_token'] = p;
    return jsonEncode(m);
  }

  /// Accept `yt-dlp -j` output pasted straight into the URL box. Returns
  /// (mediaUrl, audioUrlOrNull, suggestedName), or null if not JSON.
  (String, String?, String?)? _parseYtdlpJson(String raw) {
    if (!raw.trimLeft().startsWith('{')) return null;
    try {
      final j = jsonDecode(raw) as Map<String, dynamic>;
      final title = j['title'] as String?;
      String? name;
      if (title != null) {
        final safe = title.replaceAll(RegExp(r'[\\/:*?"<>|]'), '_');
        name = '$safe.mp4';
      }
      final list = j['requested_downloads'] as List<dynamic>?;
      String? video;
      String? audio;
      if (list != null) {
        for (final d in list) {
          if (d is! Map<String, dynamic>) continue;
          final u = d['url'] as String?;
          if (u == null || u.isEmpty) continue;
          final vc = d['vcodec']?.toString() ?? 'none';
          final ac = d['acodec']?.toString() ?? 'none';
          if (vc != 'none' && video == null) {
            video = u;
          } else if (ac != 'none' && audio == null) {
            audio = u;
          }
        }
      }
      video ??= j['url'] as String?;
      if (video == null) return null;
      return (video, audio, name);
    } catch (_) {
      return null;
    }
  }

  // ------------------------------------------------------------ probe
  Future<void> _probeLink(String value) async {
    final uri = Uri.tryParse(value);
    if (uri == null || !uri.hasScheme || !uri.scheme.startsWith('http')) return;
    setState(() => _inspecting = true);
    try {
      if (_parseYtdlpJson(value) != null) {
        setState(() => _probe = '已识别 yt-dlp 导出的直链，可直接下载');
        return;
      }
      final raw = await runInspect(value, _optionsJson());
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
    final input = _link.text.trim();
    if (input.isEmpty) {
      setState(() => _message = '请输入网址');
      return;
    }
    var url = input;
    // A pasted `yt-dlp -j` blob is already solved: take its real URL(s).
    final dumped = _parseYtdlpJson(input);
    if (dumped != null) {
      url = dumped.$1;
      if (_name.text.trim().isEmpty && dumped.$3 != null) {
        _name.text = dumped.$3!;
      }
    }
    // No forced extension: the Rust core sniffs the downloaded bytes and
    // picks the real one. Forcing ".mp4" is exactly what used to produce
    // files that AVFoundation refused to open.
    var name = _name.text.trim();
    if (name.isEmpty) name = 'uracle-download';
    final dir = await downloadsDir();
    final dest = '${dir.path}/$name';

    final task = DownloadTask(input, name);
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

    final raw = await runDownload(url, dest, _threads.round(), _optionsJson());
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
                    hintText: 'https://youtu.be/… / yt-dlp -j JSON / 直链',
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
        Card(
          child: ExpansionTile(
            leading: const Icon(Icons.tune),
            title: const Text('高级设置 · YouTube Cookie'),
            initiallyExpanded: _advanced,
            onExpansionChanged: (v) => setState(() => _advanced = v),
            children: [
              Padding(
                padding: const EdgeInsets.fromLTRB(16, 0, 16, 16),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      'YouTube 会对匿名播放端返回「Sign in to confirm you\'re not a bot」。'
                      '请在电脑浏览器登录 youtube.com，复制该站点的完整 Cookie 贴到下面。'
                      '这只使用你自己的登录态，不会绕过任何鉴权。',
                      style: Theme.of(context).textTheme.bodySmall,
                    ),
                    const SizedBox(height: 10),
                    TextField(
                      controller: _cookie,
                      maxLines: 3,
                      autocorrect: false,
                      decoration: const InputDecoration(
                        labelText: 'Cookie（可选，但 YouTube 基本必须）',
                        hintText: 'SID=…; HSID=…; SSID=…; LOGIN_INFO=…',
                        border: OutlineInputBorder(),
                      ),
                    ),
                    const SizedBox(height: 10),
                    TextField(
                      controller: _poToken,
                      autocorrect: false,
                      decoration: const InputDecoration(
                        labelText: 'Po token（可选，实验性）',
                        border: OutlineInputBorder(),
                      ),
                    ),
                    const SizedBox(height: 8),
                    Text(
                      '也可直接粘贴 yt-dlp -j 的 JSON 输出或 googlevideo.com 直链；'
                      '桌面版 uracle --ytdlp <网址> 会自动调用本机 yt-dlp 解题。',
                      style: Theme.of(context).textTheme.bodySmall,
                    ),
                  ],
                ),
              ),
            ],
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
