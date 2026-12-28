import 'package:material_ui/material_ui.dart';

import '../rust/api/app.dart' as core;
import '../search_state.dart';

Future<void> showSettingsDialog(BuildContext context, SearchState state) =>
    showDialog(context: context, builder: (_) => _SettingsDialog(state: state));

class _SettingsDialog extends StatefulWidget {
  const _SettingsDialog({required this.state});

  final SearchState state;

  @override
  State<_SettingsDialog> createState() => _SettingsDialogState();
}

class _SettingsDialogState extends State<_SettingsDialog> {
  SearchState get state => widget.state;
  late List<String> _folders = [...?state.settings?.folders];
  late bool _lyrics = state.settings?.onlineLyrics ?? false;

  Future<void> _save() async {
    await state.setFolders(_folders);
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return AlertDialog(
      title: const Text('Settings'),
      content: SizedBox(
        width: 560,
        child: SingleChildScrollView(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            mainAxisSize: MainAxisSize.min,
            children: [
              Text('Folders to search', style: theme.textTheme.titleSmall),
              const SizedBox(height: 4),
              Text(
                'Markdown notes (.md) and songs and videos in these folders, and the folders inside them, '
                'are searched. Files kept only online in OneDrive are skipped, so nothing is downloaded. '
                'Highlights, transcripts, articles, copied sites and books come straight from the Stow apps.',
                style: theme.textTheme.bodySmall,
              ),
              const SizedBox(height: 8),
              for (final f in _folders)
                ListTile(
                  dense: true,
                  contentPadding: EdgeInsets.zero,
                  leading: const Icon(Icons.folder_outlined),
                  title: Text(f, overflow: TextOverflow.ellipsis),
                  trailing: IconButton(
                    tooltip: 'Stop searching this folder',
                    icon: const Icon(Icons.close),
                    onPressed: () {
                      setState(() => _folders.remove(f));
                      _save();
                    },
                  ),
                ),
              if (_folders.isEmpty) Text('No folders: only the Stow apps are searched.', style: theme.textTheme.bodyMedium),
              const SizedBox(height: 4),
              Wrap(
                spacing: 8,
                children: [
                  OutlinedButton.icon(
                    icon: const Icon(Icons.create_new_folder_outlined, size: 18),
                    label: const Text('Add a folder…'),
                    onPressed: () async {
                      final f = await core.pickFolder();
                      if (f == null || _folders.any((x) => x.toLowerCase() == f.toLowerCase())) return;
                      setState(() => _folders.add(f));
                      await _save();
                    },
                  ),
                  TextButton(
                    child: const Text('Use the usual folders'),
                    onPressed: () async {
                      final d = await core.defaultFolders();
                      setState(() => _folders = d);
                      await _save();
                    },
                  ),
                ],
              ),
              const Divider(height: 32),
              SwitchListTile(
                contentPadding: EdgeInsets.zero,
                title: const Text('Look up missing lyrics online'),
                subtitle: const Text(
                  'For songs without lyrics, Findstow asks LRCLIB (lrclib.net), a free, open lyrics site, sending '
                  'the artist and title. Lyrics are kept on this PC so their words can be searched; song files '
                  'aren\'t changed.',
                ),
                value: _lyrics,
                onChanged: (v) {
                  setState(() => _lyrics = v);
                  state.setOnlineLyrics(v);
                },
              ),
            ],
          ),
        ),
      ),
      actions: [
        TextButton(onPressed: () => Navigator.pop(context), child: const Text('Close')),
      ],
    );
  }
}
