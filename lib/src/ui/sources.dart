import 'package:material_ui/material_ui.dart';

import '../rust/api/types.dart';

String sourceLabel(Source s) => switch (s) {
  Source.highlights => 'Highlights & notes',
  Source.podcasts => 'Podcasts & transcripts',
  Source.articles => 'Reading list',
  Source.notes => 'Markdown notes',
  Source.songs => 'Songs & lyrics',
  Source.websites => 'Saved websites',
  Source.books => 'Books',
};

/// Which app a group's results come from.
String sourceApp(Source s) => switch (s) {
  Source.highlights => 'Libstow and Sitestow',
  Source.podcasts => 'Reelstow',
  Source.articles => 'Sitestow',
  Source.notes => 'Your folders',
  Source.songs => 'Your folders',
  Source.websites => 'Sitestow',
  Source.books => 'Libstow',
};

IconData sourceIcon(Source s) => switch (s) {
  Source.highlights => Icons.border_color_outlined,
  Source.podcasts => Icons.podcasts,
  Source.articles => Icons.article_outlined,
  Source.notes => Icons.description_outlined,
  Source.songs => Icons.music_note_outlined,
  Source.websites => Icons.language,
  Source.books => Icons.menu_book_outlined,
};

const sourceOrder = [
  Source.highlights,
  Source.podcasts,
  Source.articles,
  Source.notes,
  Source.songs,
  Source.websites,
  Source.books,
];

/// Text with the parts between U+E000 and U+E001 shown as matches.
class MarkedText extends StatelessWidget {
  const MarkedText(this.text, {super.key, this.style, this.maxLines, this.overflow});

  final String text;
  final TextStyle? style;
  final int? maxLines;
  final TextOverflow? overflow;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final base = style ?? DefaultTextStyle.of(context).style;
    final mark = base.copyWith(
      fontWeight: FontWeight.w700,
      backgroundColor: theme.colorScheme.tertiaryContainer.withValues(alpha: 0.85),
      color: theme.colorScheme.onTertiaryContainer,
    );
    return Text.rich(
      TextSpan(style: base, children: spans(text, mark)),
      maxLines: maxLines,
      overflow: overflow,
    );
  }

  static List<TextSpan> spans(String text, TextStyle mark) {
    final out = <TextSpan>[];
    var rest = text.replaceAll(RegExp(r'\s+'), ' ');
    while (rest.isNotEmpty) {
      final s = rest.indexOf('\uE000');
      if (s < 0) {
        out.add(TextSpan(text: rest.replaceAll('\uE001', '')));
        break;
      }
      if (s > 0) out.add(TextSpan(text: rest.substring(0, s)));
      final e = rest.indexOf('\uE001', s);
      final end = e < 0 ? rest.length : e;
      out.add(TextSpan(text: rest.substring(s + 1, end), style: mark));
      rest = e < 0 ? '' : rest.substring(e + 1);
    }
    return out;
  }

  /// The plain text, without the match marks.
  static String plain(String text) => text.replaceAll(RegExp('[\uE000\uE001]'), '');
}
