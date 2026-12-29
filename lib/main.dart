import 'dart:ui' show AppExitResponse;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'src/rust/api/app.dart' as core;
import 'src/rust/frb_generated.dart';
import 'src/search_state.dart';
import 'src/ui/home_page.dart';

Future<void> main(List<String> args) async {
  WidgetsFlutterBinding.ensureInitialized();
  await RustLib.init();
  final state = SearchState();
  // Starting Findstow again while it is open brings this window forward, ready to type.
  const MethodChannel('findstow/open').setMethodCallHandler((call) async {
    state.focusRequest.value++;
    if (call.arguments is String) state.openLinks((call.arguments as String).split('\n'));
  });
  await state.start();
  state.openLinks(args);
  runApp(FindstowApp(state: state));
  AppLifecycleListener(onExitRequested: () async {
    await core.shutdown();
    return AppExitResponse.exit;
  });
}

class FindstowApp extends StatelessWidget {
  const FindstowApp({super.key, required this.state});

  final SearchState state;

  @override
  Widget build(BuildContext context) {
    const seed = Color(0xFF8A4FD8);
    return MaterialApp(
      title: 'Findstow',
      debugShowCheckedModeBanner: false,
      themeMode: ThemeMode.system,
      theme: ThemeData(colorScheme: ColorScheme.fromSeed(seedColor: seed), useMaterial3: true),
      darkTheme: ThemeData(
        colorScheme: ColorScheme.fromSeed(seedColor: seed, brightness: Brightness.dark),
        useMaterial3: true,
      ),
      home: HomePage(state: state),
    );
  }
}
