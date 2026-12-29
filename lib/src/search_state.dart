import 'dart:async';

import 'package:flutter/foundation.dart';

import 'rust/api/app.dart' as core;
import 'rust/api/types.dart';
import 'stow_links.dart';

/// How many results each group shows when searching everything.
const groupLimit = 5;

/// How many results one group shows on its own.
const fullLimit = 100;

String cleanError(Object e) {
  final s = e.toString();
  return s.replaceFirst(RegExp(r'^(AnyhowException|Exception)\(?'), '').replaceFirst(RegExp(r'\)$'), '').split('\n\nStack backtrace').first.trim();
}

/// What the window shows: the search, its results, the one selected and its preview.
class SearchState extends ChangeNotifier {
  String query = '';

  /// Show one group only (all of its results), or everything (null).
  Source? only;

  List<HitGroup> groups = [];
  bool searching = false;

  /// Books are searched after the rest (they are slower).
  bool searchingBooks = false;

  /// The results in the order shown, for moving with the arrow keys.
  List<Hit> get flat => [for (final g in groups) ...g.hits];

  Hit? selected;
  Preview? preview;

  /// The result `preview` is of.
  String? previewFor;
  String? previewError;

  List<SourceInfo> sources = [];
  IndexStatus? status;
  Settings? settings;
  List<String> recent = [];

  /// Messages for the snack bar.
  final messages = StreamController<String>.broadcast();

  /// Asks the window to put the cursor in the search box.
  final focusRequest = ValueNotifier<int>(0);

  /// Words another Stow app asks to search for.
  final searchRequest = ValueNotifier<String?>(null);

  /// Act on a `findstow://search?q=<words>` link among a launch's arguments.
  void openLinks(List<String> args) {
    final words = args.map((a) => stowValue(a, 'findstow://search', 'q')).nonNulls.firstOrNull;
    if (words != null) searchRequest.value = words;
  }

  Timer? _debounce;
  Timer? _statusTimer;
  int _seq = 0;
  int _previewSeq = 0;

  Future<void> start() async {
    await core.start();
    recent = core.recentSearches();
    await Future.wait([loadSources(), loadStatus(), loadSettings()]);
    _statusTimer = Timer.periodic(const Duration(seconds: 3), (_) => loadStatus());
  }

  Future<void> loadSources() async {
    sources = await core.sources();
    notifyListeners();
  }

  bool _wasWorking = false;

  Future<void> loadStatus() async {
    final s = await core.indexStatus();
    final finished = _wasWorking && !s.working;
    _wasWorking = s.working;
    status = s;
    notifyListeners();
    if (finished) {
      await loadSources();
      // New files may match what's on screen.
      if (query.trim().isNotEmpty) _run(keepSelection: true);
    }
  }

  Future<void> loadSettings() async {
    settings = await core.getSettings();
    notifyListeners();
  }

  SourceInfo? info(Source s) => sources.where((i) => i.source == s).firstOrNull;

  bool get booksAvailable => info(Source.books)?.available ?? false;

  void setQuery(String q) {
    query = q;
    _debounce?.cancel();
    if (q.trim().isEmpty) {
      _seq++;
      groups = [];
      selected = null;
      preview = null;
      searching = false;
      searchingBooks = false;
      recent = core.recentSearches();
      notifyListeners();
      return;
    }
    _debounce = Timer(const Duration(milliseconds: 180), _run);
  }

  /// Search again now (Enter in the box, a recent search, a group chosen).
  void searchNow([String? q]) {
    if (q != null) query = q;
    _debounce?.cancel();
    if (query.trim().isEmpty) return;
    _run();
  }

  void showOnly(Source? s) {
    if (only == s) return;
    only = s;
    selected = null;
    preview = null;
    notifyListeners();
    if (query.trim().isNotEmpty) _run();
  }

  Future<void> _run({bool keepSelection = false}) async {
    final seq = ++_seq;
    final q = query;
    final source = only;
    searching = true;
    notifyListeners();
    final limit = source == null ? groupLimit : fullLimit;
    List<HitGroup> found;
    try {
      found = source == Source.books ? [] : await core.search(input: q, only: source, limit: limit);
    } catch (e) {
      found = [];
      messages.add(cleanError(e));
    }
    if (seq != _seq) return;
    final previous = selected;
    groups = found;
    searching = false;
    final wantBooks = booksAvailable && (source == null || source == Source.books);
    searchingBooks = wantBooks;
    _keepOrSelect(keepSelection ? previous : null);
    notifyListeners();
    if (!wantBooks) return;
    try {
      final books = await core.searchBooks(input: q, limit: limit);
      if (seq != _seq) return;
      if (books.total > 0 || source == Source.books) {
        groups = [...groups.where((g) => g.source != Source.books), books];
      }
    } catch (_) {}
    if (seq != _seq) return;
    searchingBooks = false;
    if (selected == null) _keepOrSelect(null);
    notifyListeners();
  }

  void _keepOrSelect(Hit? previous) {
    final all = flat;
    final again = previous == null ? null : all.where((h) => h.target == previous.target).firstOrNull;
    if (again != null) {
      selected = again;
      return;
    }
    select(all.firstOrNull);
  }

  void select(Hit? h) {
    selected = h;
    preview = null;
    previewError = null;
    notifyListeners();
    if (h == null) return;
    final seq = ++_previewSeq;
    final q = query;
    core.preview(target: h.target, input: q).then((p) {
      if (seq != _previewSeq) return;
      preview = p;
      previewFor = h.target;
      notifyListeners();
    }, onError: (Object e) {
      if (seq != _previewSeq) return;
      previewError = cleanError(e);
      notifyListeners();
    });
  }

  /// Move the selection by `step` results.
  void move(int step) {
    final all = flat;
    if (all.isEmpty) return;
    final i = selected == null ? -1 : all.indexWhere((h) => h.target == selected!.target);
    select(all[(i + step).clamp(0, all.length - 1)]);
  }

  /// Do an action of the selected result (the primary one when `id` is null).
  Future<void> act([String? id]) async {
    final h = selected;
    if (h == null) return;
    var action = id;
    if (action == null) {
      final p = preview;
      if (p == null || previewFor != h.target) return;
      action = p.actions.where((a) => a.primary).firstOrNull?.id ?? p.actions.firstOrNull?.id;
      if (action == null) return;
    }
    try {
      final r = await core.openResult(target: h.target, input: query, action: action);
      messages.add(r);
      await core.rememberSearch(input: query);
    } catch (e) {
      messages.add(cleanError(e));
    }
  }

  Future<void> setFolders(List<String> folders) async {
    await core.setFolders(folders: folders);
    await loadSettings();
    await loadStatus();
  }

  Future<void> setOnlineLyrics(bool on) async {
    await core.setOnlineLyrics(enabled: on);
    await loadSettings();
    await loadStatus();
  }

  Future<void> reindex() async {
    await core.reindex();
    await Future<void>.delayed(const Duration(milliseconds: 600));
    await loadStatus();
  }

  Future<void> clearRecent() async {
    await core.clearRecentSearches();
    recent = [];
    notifyListeners();
  }

  @override
  void dispose() {
    _debounce?.cancel();
    _statusTimer?.cancel();
    messages.close();
    focusRequest.dispose();
    searchRequest.dispose();
    super.dispose();
  }
}
