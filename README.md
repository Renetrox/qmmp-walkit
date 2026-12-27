# Walkit for Qmmp 2

Qt 6 UI plugin for modern Winamp skins (.wal) on Linux. The C++ interface
uses Qmmp for playback and the Rust Walkit engine for skin rendering and MAKI.
Supply your own skin. No Winamp resources are distributed here.

## Build

Install CMake 3.18+, a C++17 compiler, Qt 6 Widgets and Network development
files, pkg-config, Qmmp development files (qmmpui >= 2.3), and current stable
Rust with Cargo. Cargo may download dependencies on the first build.

```sh
pkg-config --modversion qmmpui
cmake -S . -B build -DCMAKE_BUILD_TYPE=Release
cmake --build build --target walkit
DESTDIR="$PWD/build/stage" cmake --install build
```

If pkg-config cannot find qmmpui, add the directory containing qmmpui.pc
to PKG_CONFIG_PATH. Staging leaves the system installation untouched.
Check the staged Ui directory against your Qmmp plugin directory.
Override it at configure time with -DWALKIT_UI_DIR=/absolute/path/to/Ui.
CMake builds the locked Rust dev profile with per-package optimizations.

## Install on Linux

Run the commands above from the repository root. The last command stages
the plugin under `build/stage` for inspection. Qmmp still needs the module
in its own `Ui` directory. Check both paths before installing.

```sh
find build/stage -name libwalkit.so -print
grep '^WALKIT_UI_DIR:PATH=' build/CMakeCache.txt
```

The staged path should end with the configured directory and `/libwalkit.so`.
Confirm that the directory belongs to the Qmmp installation you use and
contains its other UI plugins. If it differs, replace the example path below
and repeat the build and staging steps.

```sh
cmake -S . -B build -DWALKIT_UI_DIR=/absolute/path/to/plugins/Ui
```

Quit Qmmp completely, including its tray process. If the destination already
contains `libwalkit.so`, back it up outside the plugin directory first.
For a system directory, run the following from a trusted standalone build.
Omit `sudo` for a user-writable destination.

```sh
sudo cmake --install build
```

Check that the install log lists the expected absolute path to
`libwalkit.so`. Save that path for removal.

## Test in Qmmp

Use a local audio file and two compatible modern `.wal` skins.
These are manual checks with expected results.

| Action | Expected result |
| --- | --- |
| Open Preferences → Plugins → Interfaces, select Walkit and restart Qmmp. | Walkit is listed and the selected interface opens after restart. |
| Load the first local `.wal`. | The skin appears and its controls respond. |
| Play a local track, pause, then resume. | Audio starts, stops on pause and resumes from the paused position. |
| Seek to the middle of the track. | The elapsed time and playback position move to the selected point. |
| Switch to the second skin during playback. | The appearance changes and playback controls still work. |

## Uninstall

Select another interface, restart to confirm it works, then quit Qmmp
completely. Replace the example below with the exact file path saved during
installation. Remove only the copy you installed manually. If you replaced
an earlier build, restore your backup to that path instead.

```sh
sudo rm -i -- /absolute/path/to/plugins/Ui/libwalkit.so
```

Restart Qmmp and confirm that the other interface still opens.

## Troubleshooting

- **qmmpui missing or too old** — Run `pkg-config --modversion qmmpui`.
  Install the development package for Qmmp 2.3 or later and check that
  `PKG_CONFIG_PATH` points to the directory containing the matching `qmmpui.pc`.
- **Qt or Rust missing** — Check the Qt 6 Widgets and Network development
  packages and run `rustc --version` and `cargo --version` in the build shell.
  Rerun CMake after correcting the environment.
- **Walkit missing after restart** — Compare the install log with the active
  Qmmp plugin directory. A file only under `build/stage` is still staged.
  Start Qmmp from a terminal and check for loader errors.
- **A skin fails to load** — Try another local modern `.wal` to isolate
  skin-specific behavior. Include the skin name and terminal output in reports.

## Contributing

For in-tree builds, add this directory with add_subdirectory after the
qmmp and qmmpui targets are defined and PLUGIN_DIR is set.
Keep Qt integration changes in engine/wal.cpp and engine/*.h, and Rust
host changes in engine/src.
Report Qmmp, Qt and Rust versions with reproduction steps.

## License and provenance

GPL-3.0-or-later. See LICENSE. The Rust host and rasterizer adapt the
[Walkit example](https://github.com/mattijsf/walkit/tree/9d67e806067c74942bd4878af400f890e7817c67).
The bundled Walkit 1.3.1 source retains a local change in
walkit/crates/walkit/src/runtime/build.rs for legacy Wasabi frame names.
The workspace is reduced to the core crate. Upstream example assets and
external test fixtures are omitted. The standalone preview takes a skin path.
