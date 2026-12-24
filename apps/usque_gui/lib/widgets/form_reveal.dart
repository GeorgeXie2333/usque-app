import 'package:flutter/material.dart';

import '../core/usque_motion.dart';
import '../core/usque_theme.dart';

/// Reveal the entire decorated control, including its label and validation
/// message. TextField's caret scrolling alone only reveals the editable line.
class FormReveal extends StatefulWidget {
  const FormReveal({required this.child, this.error, super.key});

  final Widget child;
  final String? error;

  @override
  State<FormReveal> createState() => _FormRevealState();
}

class _FormRevealState extends State<FormReveal> {
  int _revision = 0;

  @override
  void initState() {
    super.initState();
    _reveal();
  }

  @override
  void didUpdateWidget(FormReveal oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.error != oldWidget.error && widget.error != null) _reveal();
  }

  void _reveal() {
    final revision = ++_revision;
    final binding = WidgetsBinding.instance;
    Duration? start;
    void afterLayout(Duration now) {
      if (!mounted || revision != _revision) return;
      final box = context.findRenderObject() as RenderBox?;
      if (box == null || !box.attached || !box.hasSize) return;
      box.showOnScreen(rect: box.paintBounds.inflate(UsqueSpace.s));
      // An enclosing AnimatedSize can still clip the field on its first
      // frame. Follow the existing layout animation without starting a ticker.
      start ??= now;
      if (binding.hasScheduledFrame && now - start! < UsqueMotion.gentle) {
        binding.addPostFrameCallback(afterLayout);
      }
    }

    binding.addPostFrameCallback(afterLayout);
  }

  @override
  Widget build(BuildContext context) => widget.child;
}
