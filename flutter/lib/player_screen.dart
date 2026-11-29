import 'dart:io';

import 'package:flutter/material.dart';
import 'package:video_player/video_player.dart';

import 'task.dart';

class PlayerScreen extends StatefulWidget {
  final SavedFile file;

  const PlayerScreen({super.key, required this.file});

  @override
  State<PlayerScreen> createState() => _PlayerScreenState();
}

class _PlayerScreenState extends State<PlayerScreen> {
  VideoPlayerController? _controller;
  String? _error;

  @override
  void initState() {
    super.initState();
    _init();
  }

  Future<void> _init() async {
    try {
      final c = VideoPlayerController.file(File(widget.file.file.path));
      await c.initialize();
      await c.setLooping(true);
      if (!mounted) return;
      setState(() => _controller = c);
      await c.play();
    } catch (e) {
      if (mounted) setState(() => _error = '$e');
    }
  }

  @override
  void dispose() {
    _controller?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final c = _controller;
    return Scaffold(
      appBar: AppBar(title: Text(widget.file.name)),
      body: Center(
        child: _error != null
            ? Padding(
                padding: const EdgeInsets.all(24),
                child: Text('无法播放：$_error', textAlign: TextAlign.center),
              )
            : c == null
                ? const CircularProgressIndicator()
                : Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      AspectRatio(
                        aspectRatio: c.value.aspectRatio,
                        child: VideoPlayer(c),
                      ),
                      const SizedBox(height: 12),
                      VideoProgressIndicator(c, allowScrubbing: true),
                      const SizedBox(height: 12),
                      Row(
                        mainAxisAlignment: MainAxisAlignment.center,
                        children: [
                          IconButton(
                            icon: Icon(c.value.isPlaying
                                ? Icons.pause_circle_filled
                                : Icons.play_circle_filled),
                            iconSize: 44,
                            onPressed: () => setState(() {
                              c.value.isPlaying ? c.pause() : c.play();
                            }),
                          ),
                        ],
                      ),
                    ],
                  ),
      ),
    );
  }
}
