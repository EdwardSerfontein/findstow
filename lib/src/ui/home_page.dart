import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../rust/api/types.dart';
import '../search_state.dart';
import 'settings_dialog.dart';
import 'sources.dart';

class HomePage extends StatefulWidget {
  const HomePage({super.key, required this.state});

  final SearchState state;

  @override
  State<HomePage> createState() => _HomePageState();
}

class _HomePageState extends State<HomePage> {
  SearchState get state => widget.state;
  final _input = TextEditingController();
  final _focus = FocusNode();
  final _results = ScrollController();
  final _itemKeys = <String, GlobalKey>{};
  StreamSubscription<String>? _messages;

  @override
  void initState() {
    super.initState();
    _messages = state.messages.stream.listen((m) {
      if (!mounted) return;
      ScaffoldMessenger.of(context)
        ..hideCurrentSnackBar()
        ..showSnackBar(SnackBar(content: Text(m), duration: const Duration(seconds: 3)));
    });
    state.focusRequest.addListener(_focusSearch);
    state.searchRequest.addListener(_onSearchRequest);
    WidgetsBinding.instance.addPostFrameCallback((_) => _onSearchRequest());
    state.addListener(_onChange);
  }

  @override
  void dispose() {
    _messages?.cancel();
    state.focusRequest.removeListener(_focusSearch);
    state.searchRequest.removeListener(_onSearchRequest);
    state.removeListener(_onChange);
    _input.dispose();
    _focus.dispose();
    _results.dispose();
    super.dispose();
  }

  void _onChange() {
    if (mounted) setState(() {});
  }

  void _focusSearch() {
    _focus.requestFocus();
    _input.selection = TextSelection(baseOffset: 0, extentOffset: _input.text.length);
  }

  void _onSearchRequest() {
    final words = state.searchRequest.value;
    if (words == null || !mounted) return;
    state.searchRequest.value = null;
    Navigator.of(context).popUntil((r) => r.isFirst);
    state.showOnly(null);
    _setText(words);
  }

  void _setText(String q) {
    _input.text = q;
    _input.selection = TextSelection.collapsed(offset: q.length);
    state.searchNow(q);
    _focus.requestFocus();
  }

  void _move(int step) {
    state.move(step);
    // Keep the selected result in view.
    final key = _itemKeys[state.selected?.target];
    final ctx = key?.currentContext;
    if (ctx != null) Scrollable.ensureVisible(ctx, alignmentPolicy: ScrollPositionAlignmentPolicy.keepVisibleAtEnd);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final ctx = _itemKeys[state.selected?.target]?.currentContext;
      if (ctx != null) {
        Scrollable.ensureVisible(
          ctx,
          alignmentPolicy: step > 0 ? ScrollPositionAlignmentPolicy.keepVisibleAtEnd : ScrollPositionAlignmentPolicy.keepVisibleAtStart,
          duration: const Duration(milliseconds: 80),
        );
      }
    });
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return CallbackShortcuts(
      bindings: {
        const SingleActivator(LogicalKeyboardKey.keyF, control: true): _focusSearch,
        const SingleActivator(LogicalKeyboardKey.keyL, control: true): _focusSearch,
        const SingleActivator(LogicalKeyboardKey.arrowDown): () => _move(1),
        const SingleActivator(LogicalKeyboardKey.arrowUp): () => _move(-1),
        const SingleActivator(LogicalKeyboardKey.pageDown): () => _move(8),
        const SingleActivator(LogicalKeyboardKey.pageUp): () => _move(-8),
        const SingleActivator(LogicalKeyboardKey.enter, control: true): () => state.act('folder'),
        const SingleActivator(LogicalKeyboardKey.escape): () {
          if (_input.text.isNotEmpty) {
            _input.clear();
            state.setQuery('');
          } else if (state.only != null) {
            state.showOnly(null);
          }
          _focus.requestFocus();
        },
      },
      child: Scaffold(
        body: Column(
          children: [
            _searchBar(theme),
            if (state.query.trim().isNotEmpty) _filters(theme),
            const Divider(height: 1),
            Expanded(
              child: state.query.trim().isEmpty
                  ? _start(theme)
                  : Row(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        Expanded(flex: 11, child: _resultList(theme)),
                        const VerticalDivider(width: 1),
                        Expanded(flex: 9, child: _previewPane(theme)),
                      ],
                    ),
            ),
            _statusBar(theme),
          ],
        ),
      ),
    );
  }

  // ------------------------------------------------------------ search box

  Widget _searchBar(ThemeData theme) {
    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 16, 12, 12),
      child: Row(
        children: [
          Icon(Icons.manage_search, size: 30, color: theme.colorScheme.primary),
          const SizedBox(width: 12),
          Expanded(
            child: TextField(
              controller: _input,
              focusNode: _focus,
              autofocus: true,
              style: theme.textTheme.titleMedium,
              decoration: InputDecoration(
                hintText: 'Search your highlights, transcripts, articles, notes, songs, sites and books',
                prefixIcon: const Icon(Icons.search),
                suffixIcon: _input.text.isEmpty
                    ? null
                    : IconButton(
                        tooltip: 'Clear (Esc)',
                        icon: const Icon(Icons.close),
                        onPressed: () {
                          _input.clear();
                          state.setQuery('');
                          _focus.requestFocus();
                        },
                      ),
                border: const OutlineInputBorder(borderRadius: BorderRadius.all(Radius.circular(28))),
                contentPadding: const EdgeInsets.symmetric(horizontal: 20, vertical: 14),
              ),
              onChanged: (v) {
                setState(() {});
                state.setQuery(v);
              },
              onSubmitted: (_) {
                state.act();
                _focus.requestFocus();
              },
            ),
          ),
          const SizedBox(width: 8),
          IconButton(
            tooltip: 'Settings',
            icon: const Icon(Icons.settings_outlined),
            onPressed: () => showSettingsDialog(context, state),
          ),
        ],
      ),
    );
  }

  Widget _filters(ThemeData theme) {
    final counts = {for (final g in state.groups) g.source: g.total};
    final shown = sourceOrder.where((s) => counts.containsKey(s) || state.only == s).toList();
    final total = counts.values.fold<int>(0, (a, b) => a + b);
    return SizedBox(
      height: 48,
      child: ListView(
        scrollDirection: Axis.horizontal,
        padding: const EdgeInsets.fromLTRB(20, 0, 20, 8),
        children: [
          ChoiceChip(
            label: Text(state.only == null && total > 0 ? 'Everything · ${_count(total)}' : 'Everything'),
            selected: state.only == null,
            onSelected: (_) => state.showOnly(null),
          ),
          for (final s in shown) ...[
            const SizedBox(width: 8),
            ChoiceChip(
              avatar: Icon(sourceIcon(s), size: 18),
              label: Text(counts[s] == null ? sourceLabel(s) : '${sourceLabel(s)} · ${_count(counts[s]!)}'),
              selected: state.only == s,
              onSelected: (_) => state.showOnly(state.only == s ? null : s),
            ),
          ],
          if (state.searching || state.searchingBooks) ...[
            const SizedBox(width: 12),
            const Center(child: SizedBox.square(dimension: 16, child: CircularProgressIndicator(strokeWidth: 2))),
            const SizedBox(width: 8),
            Center(
              child: Text(
                state.searchingBooks && !state.searching ? 'Searching the books…' : 'Searching…',
                style: theme.textTheme.bodySmall,
              ),
            ),
          ],
        ],
      ),
    );
  }

  static String _count(int n) => n >= 1000 ? '${(n / 1000).toStringAsFixed(n >= 10000 ? 0 : 1)}k' : '$n';

  // ------------------------------------------------------------ results

  Widget _resultList(ThemeData theme) {
    final groups = state.groups;
    if (groups.isEmpty || groups.every((g) => g.hits.isEmpty && g.note.isEmpty)) {
      if (state.searching || state.searchingBooks) return const SizedBox();
      return _nothingFound(theme);
    }
    final children = <Widget>[];
    for (final g in groups) {
      children.add(_groupHeader(theme, g));
      if (g.hits.isEmpty && g.note.isNotEmpty) {
        children.add(Padding(
          padding: const EdgeInsets.fromLTRB(24, 0, 16, 12),
          child: Text(g.note, style: theme.textTheme.bodySmall),
        ));
      }
      for (final h in g.hits) {
        children.add(_hitTile(theme, h));
      }
      if (state.only == null && g.total > g.hits.length) {
        children.add(Padding(
          padding: const EdgeInsets.only(left: 12, bottom: 8),
          child: Align(
            alignment: Alignment.centerLeft,
            child: TextButton(
              onPressed: () => state.showOnly(g.source),
              child: Text('Show all ${g.total} in ${sourceLabel(g.source)}'),
            ),
          ),
        ));
      }
      if (state.only != null && g.total > g.hits.length) {
        children.add(Padding(
          padding: const EdgeInsets.all(16),
          child: Text(
            'Showing the best ${g.hits.length} of ${g.total}. Add words to narrow it down.',
            style: theme.textTheme.bodySmall,
          ),
        ));
      }
    }
    return Scrollbar(
      controller: _results,
      child: ListView(controller: _results, padding: const EdgeInsets.only(bottom: 16), children: children),
    );
  }

  Widget _groupHeader(ThemeData theme, HitGroup g) {
    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 14, 16, 6),
      child: Row(
        children: [
          Icon(sourceIcon(g.source), size: 18, color: theme.colorScheme.primary),
          const SizedBox(width: 8),
          Text(sourceLabel(g.source), style: theme.textTheme.titleSmall?.copyWith(color: theme.colorScheme.primary)),
          const SizedBox(width: 8),
          Text('${g.total} · ${sourceApp(g.source)}', style: theme.textTheme.bodySmall),
        ],
      ),
    );
  }

  Widget _hitTile(ThemeData theme, Hit h) {
    final selected = state.selected?.target == h.target;
    final key = _itemKeys.putIfAbsent(h.target, GlobalKey.new);
    final muted = theme.textTheme.bodySmall?.copyWith(color: theme.colorScheme.onSurfaceVariant);
    return Padding(
      key: key,
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 1),
      child: Material(
        color: selected ? theme.colorScheme.secondaryContainer : Colors.transparent,
        borderRadius: BorderRadius.circular(12),
        child: Semantics(
          button: true,
          selected: selected,
          label: '${MarkedText.plain(h.title)}, ${h.kind}',
          child: InkWell(
            borderRadius: BorderRadius.circular(12),
            onTap: () {
              state.select(h);
              _focus.requestFocus();
            },
            onDoubleTap: () {
              state.select(h);
              Future<void>.delayed(const Duration(milliseconds: 250), () => state.act());
            },
            child: Padding(
              padding: const EdgeInsets.fromLTRB(12, 8, 12, 8),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Row(
                    children: [
                      Expanded(
                        child: MarkedText(
                          h.title,
                          style: theme.textTheme.bodyLarge?.copyWith(fontWeight: FontWeight.w600),
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                        ),
                      ),
                      if (h.place.isNotEmpty) ...[
                        const SizedBox(width: 8),
                        Container(
                          padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
                          decoration: BoxDecoration(
                            color: theme.colorScheme.primaryContainer,
                            borderRadius: BorderRadius.circular(10),
                          ),
                          child: Text(h.place, style: theme.textTheme.labelSmall?.copyWith(color: theme.colorScheme.onPrimaryContainer)),
                        ),
                      ],
                    ],
                  ),
                  const SizedBox(height: 2),
                  MarkedText('${h.kind} · ${h.subtitle}', style: muted, maxLines: 1, overflow: TextOverflow.ellipsis),
                  if (h.snippet.trim().isNotEmpty) ...[
                    const SizedBox(height: 4),
                    MarkedText(h.snippet, style: theme.textTheme.bodyMedium, maxLines: 2, overflow: TextOverflow.ellipsis),
                  ],
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }

  Widget _nothingFound(ThemeData theme) {
    final quoted = state.query.contains('"');
    return Center(
      child: Padding(
        padding: const EdgeInsets.all(32),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(Icons.search_off, size: 48, color: theme.colorScheme.outline),
            const SizedBox(height: 12),
            Text(
              state.only == null ? 'Nothing found for “${state.query.trim()}”' : 'Nothing in ${sourceLabel(state.only!)}',
              style: theme.textTheme.titleMedium,
              textAlign: TextAlign.center,
            ),
            const SizedBox(height: 8),
            Text(
              quoted
                  ? 'Phrases in quotes must match exactly. Try without the quotes.'
                  : 'Every word must be there. Try fewer words, or check the spelling.',
              style: theme.textTheme.bodyMedium,
              textAlign: TextAlign.center,
            ),
            if (state.only != null) ...[
              const SizedBox(height: 12),
              FilledButton.tonal(onPressed: () => state.showOnly(null), child: const Text('Search everything')),
            ],
          ],
        ),
      ),
    );
  }

  // ------------------------------------------------------------ preview

  Widget _previewPane(ThemeData theme) {
    final h = state.selected;
    if (h == null) {
      return Center(child: Text('Choose a result to see it here', style: theme.textTheme.bodyMedium));
    }
    final p = state.preview;
    if (p == null) {
      if (state.previewError != null) {
        return Center(child: Padding(padding: const EdgeInsets.all(24), child: Text(state.previewError!)));
      }
      return const Center(child: SizedBox.square(dimension: 24, child: CircularProgressIndicator(strokeWidth: 2)));
    }
    return _PreviewView(key: ValueKey(h.target), state: state, hit: h, preview: p);
  }

  // ------------------------------------------------------------ start page

  Widget _start(ThemeData theme) {
    final st = state.status;
    final unchecked = st?.songsLyricsUnchecked ?? 0;
    final lyricsOn = state.settings?.onlineLyrics ?? false;
    return ListView(
      padding: const EdgeInsets.fromLTRB(28, 20, 28, 28),
      children: [
        Text('One search across everything you keep', style: theme.textTheme.headlineSmall),
        const SizedBox(height: 6),
        Text(
          'Type to search. Use the arrow keys to move, Enter to open at the exact spot, '
          'Ctrl+Enter to show the file in its folder. Put words in "quotes" for an exact phrase.',
          style: theme.textTheme.bodyMedium,
        ),
        if (state.recent.isNotEmpty) ...[
          const SizedBox(height: 20),
          Row(
            children: [
              Text('Recent searches', style: theme.textTheme.titleSmall),
              const Spacer(),
              TextButton(onPressed: state.clearRecent, child: const Text('Clear')),
            ],
          ),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              for (final r in state.recent)
                ActionChip(avatar: const Icon(Icons.history, size: 18), label: Text(r), onPressed: () => _setText(r)),
            ],
          ),
        ],
        if (!lyricsOn && unchecked > 0) ...[
          const SizedBox(height: 20),
          Card(
            color: theme.colorScheme.secondaryContainer,
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: Row(
                children: [
                  Icon(Icons.lyrics_outlined, color: theme.colorScheme.onSecondaryContainer),
                  const SizedBox(width: 16),
                  Expanded(
                    child: Text(
                      '$unchecked of your songs have no lyrics, so their words can\'t be searched. '
                      'Findstow can look them up on LRCLIB, a free, open lyrics site: it sends each song\'s '
                      'artist and title, one a second, and keeps the lyrics on this PC. Your song files aren\'t changed.',
                      style: theme.textTheme.bodyMedium?.copyWith(color: theme.colorScheme.onSecondaryContainer),
                    ),
                  ),
                  const SizedBox(width: 16),
                  FilledButton(onPressed: () => state.setOnlineLyrics(true), child: const Text('Find lyrics')),
                ],
              ),
            ),
          ),
        ],
        const SizedBox(height: 24),
        Text('What Findstow searches', style: theme.textTheme.titleSmall),
        const SizedBox(height: 8),
        LayoutBuilder(
          builder: (context, c) {
            final columns = c.maxWidth > 900 ? 3 : (c.maxWidth > 560 ? 2 : 1);
            final width = (c.maxWidth - (columns - 1) * 12) / columns;
            return Wrap(
              spacing: 12,
              runSpacing: 12,
              children: [
                for (final s in sourceOrder)
                  SizedBox(width: width, child: _sourceCard(theme, s)),
              ],
            );
          },
        ),
      ],
    );
  }

  Widget _sourceCard(ThemeData theme, Source s) {
    final info = state.info(s);
    final ok = info?.available ?? false;
    return Card(
      elevation: 0,
      color: ok ? theme.colorScheme.surfaceContainerHigh : theme.colorScheme.surfaceContainerLow,
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Row(
          children: [
            Icon(sourceIcon(s), color: ok ? theme.colorScheme.primary : theme.colorScheme.outline),
            const SizedBox(width: 12),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(sourceLabel(s), style: theme.textTheme.titleSmall),
                  const SizedBox(height: 2),
                  Text(info?.detail ?? '…', style: theme.textTheme.bodySmall),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }

  // ------------------------------------------------------------ status

  Widget _statusBar(ThemeData theme) {
    final st = state.status;
    if (st == null) return const SizedBox(height: 4);
    final text = st.working
        ? st.message
        : '${_plural(st.notes, 'note', 'notes')} and ${_plural(st.songs, 'song or video', 'songs and videos')} indexed'
              '${st.songsWithLyrics > 0 ? ' (${st.songsWithLyrics} with lyrics)' : ''}';
    return Container(
      color: theme.colorScheme.surfaceContainerLow,
      padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 5),
      child: Row(
        children: [
          if (st.working) ...[
            const SizedBox.square(dimension: 12, child: CircularProgressIndicator(strokeWidth: 2)),
            const SizedBox(width: 8),
          ],
          Expanded(child: Text(text, style: theme.textTheme.bodySmall, overflow: TextOverflow.ellipsis)),
          TextButton(
            onPressed: st.working ? null : state.reindex,
            child: const Text('Look for new files'),
          ),
        ],
      ),
    );
  }
}

class _PreviewView extends StatefulWidget {
  const _PreviewView({super.key, required this.state, required this.hit, required this.preview});

  final SearchState state;
  final Hit hit;
  final Preview preview;

  @override
  State<_PreviewView> createState() => _PreviewViewState();
}

class _PreviewViewState extends State<_PreviewView> {
  final _focusKey = GlobalKey();
  final _scroll = ScrollController();

  @override
  void initState() {
    super.initState();
    // Bring the line the result points at into view.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final ctx = _focusKey.currentContext;
      if (ctx != null) Scrollable.ensureVisible(ctx, alignment: 0.3);
    });
  }

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final p = widget.preview;
    final h = widget.hit;
    final mono = p.lines.any((l) => RegExp(r'^\d+$').hasMatch(l.label));
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(20, 16, 20, 8),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  Icon(sourceIcon(h.source), size: 16, color: theme.colorScheme.primary),
                  const SizedBox(width: 6),
                  Text(h.kind, style: theme.textTheme.labelMedium?.copyWith(color: theme.colorScheme.primary)),
                  if (h.place.isNotEmpty) Text(' · ${h.place}', style: theme.textTheme.labelMedium),
                ],
              ),
              const SizedBox(height: 6),
              MarkedText(p.title, style: theme.textTheme.titleLarge),
              const SizedBox(height: 2),
              SelectableText(p.subtitle, style: theme.textTheme.bodySmall, maxLines: 2),
              const SizedBox(height: 12),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [
                  for (final a in p.actions)
                    a.primary
                        ? FilledButton.icon(
                            onPressed: () => widget.state.act(a.id),
                            icon: Icon(_actionIcon(a.id), size: 18),
                            label: Text(a.label),
                          )
                        : OutlinedButton.icon(
                            onPressed: () => widget.state.act(a.id),
                            icon: Icon(_actionIcon(a.id), size: 18),
                            label: Text(a.label),
                          ),
                  OutlinedButton.icon(
                    onPressed: () {
                      final text = p.lines.where((l) => l.focus).map((l) => l.text).join('\n');
                      Clipboard.setData(ClipboardData(text: MarkedText.plain(text.isEmpty ? h.snippet : text)));
                      widget.state.messages.add('Copied');
                    },
                    icon: const Icon(Icons.copy, size: 18),
                    label: const Text('Copy'),
                  ),
                ],
              ),
            ],
          ),
        ),
        const Divider(height: 1),
        Expanded(
          child: p.lines.isEmpty
              ? Padding(
                  padding: const EdgeInsets.all(20),
                  child: MarkedText(h.snippet.isEmpty ? 'Nothing more to show.' : h.snippet, style: theme.textTheme.bodyMedium),
                )
              : Scrollbar(
                  controller: _scroll,
                  child: SingleChildScrollView(
                    controller: _scroll,
                    padding: const EdgeInsets.fromLTRB(12, 12, 16, 24),
                    child: SelectionArea(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [for (final l in p.lines) _line(theme, l, mono)],
                      ),
                    ),
                  ),
                ),
        ),
      ],
    );
  }

  Widget _line(ThemeData theme, PreviewLine l, bool mono) {
    return Container(
      key: l.focus ? _focusKey : null,
      margin: const EdgeInsets.only(bottom: 2),
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 5),
      decoration: BoxDecoration(
        color: l.focus ? theme.colorScheme.primaryContainer.withValues(alpha: 0.55) : null,
        borderRadius: BorderRadius.circular(8),
        border: l.focus ? Border(left: BorderSide(color: theme.colorScheme.primary, width: 3)) : null,
      ),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (l.label.isNotEmpty)
            SizedBox(
              width: 56,
              child: Text(
                l.label,
                style: theme.textTheme.bodySmall?.copyWith(
                  color: theme.colorScheme.outline,
                  fontFeatures: const [FontFeature.tabularFigures()],
                ),
              ),
            ),
          Expanded(
            child: MarkedText(
              l.text.isEmpty ? ' ' : l.text,
              style: mono
                  ? theme.textTheme.bodyMedium?.copyWith(fontFamily: 'Consolas', height: 1.35)
                  : theme.textTheme.bodyMedium?.copyWith(height: 1.45),
            ),
          ),
        ],
      ),
    );
  }

  static IconData _actionIcon(String id) => switch (id) {
    'app' => Icons.open_in_new,
    'line' => Icons.edit_note,
    'page' => Icons.open_in_browser,
    'folder' => Icons.folder_open,
    'file' => Icons.play_arrow,
    'project' => Icons.create_new_folder_outlined,
    _ => Icons.open_in_new,
  };
}

String _plural(int n, String one, String many) => n == 1 ? '1 $one' : '$n $many';
