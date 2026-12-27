# Walkit for Qmmp 2

**Bring modern Winamp skins (`.wal`) back to Linux, inside Qmmp.**

Walkit for Qmmp is an independent, open-source Qt 6 user interface plugin
that brings modern Winamp skins to [Qmmp](https://qmmp.ylsoftware.com/).
It uses Qmmp's own audio playback, playlist and equalizer, while the
[Walkit](https://github.com/mattijsf/walkit) Rust engine handles skin
rendering and MAKI scripts.

It is loaded as a native Qmmp interface module (`libwalkit.so`), not as
a separate player. Qmmp's existing classic skin interface remains available
as an alternative.

## Screenshots

![MMD3 running in Qmmp with Walkit](docs/screenshots/mmd3.webp)

*MMD3 by Sven Kistner, running as a modern-skin interface in Qmmp.*

![Modern skins collection integrated into Qmmp preferences](docs/screenshots/skin-manager.webp)

*Modern skin collection in Qmmp's preferences, showing MMD3 and
Millennial Boombox (by sambaneko). These screenshots demonstrate
user-supplied skins; the skin archives themselves are not included.*

## Features

- Modern Winamp `.wal` skin support, including Walkit's XML layout and
  MAKI script handling.
- A skin collection integrated into Qmmp preferences: install multiple
  skins, view thumbnails and author information where available, apply
  skins with a double-click, or remove unused skins.
- Skin switching without launching another application.
- Qmmp playback controls, playlist navigation and equalizer integration.
- Audio spectrum, waveform and VU data for compatible skins, using shared
  audio snapshots and on-demand FFT processing.
- Adjustable drawing frequency: automatic, 60, 40, 30, 20 or 15 FPS.
  The 20 FPS setting is intended for lower-powered hardware. The drawing
  cap is separate from the MAKI script clock.
- Persistence of the active skin and supported color theme selections.
- No separate playback backend or additional launcher required.

## Compatibility and status

This is an experimental plugin for Linux, targeting Qmmp 2.3 or later
built with Qt 6. Modern skins vary widely in their use of MAKI and
Wasabi features; not every skin or script is guaranteed to work.
Current interface labels are primarily in Spanish.

The plugin does not include Winamp skin archives or the original Wasabi
resource packages. Supply your own compatible `.wal` files. Some skins
may require additional resources from a separately supplied Wasabi base.
The screenshots are illustrative, not a guarantee of full compatibility
with every feature of the skins shown.

## Getting started

After building and installing the module below:

1. Open Qmmp preferences, go to **Plugins → User interfaces**, select
   **Walkit · Winamp Modern (.wal)** and restart Qmmp.
2. On first launch, install or select a local `.wal` skin in the skin
   collection.
3. To manage skins later, right-click the player and choose
   **Preferencias de Qmmp…** → **Skins modernas**. Use **Instalar…** to
   add files and double-click a skin to apply it.
4. If visualizations or animations consume too much CPU, right-click the
   player and choose **Frecuencia de dibujo** → **20 fps · Bajo consumo**
   (or 15 fps). Actual CPU usage depends on the skin and the hardware.
5. To return to the classic Qmmp interface, select the other interface
   module in Preferences and restart.

## Build

Install CMake 3.18+, a C++17 compiler, Qt 6 Widgets and Network development
files, pkg-config, Qmmp development files (qmmpui >= 2.3), and current stable
Rust with Cargo. Cargo may download dependencies on the first build.

```sh
git clone https://github.com/Renetrox/qmmp-walkit.git
cd qmmp-walkit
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
| Open the modern skin collection and install two `.wal` files. | Both skins appear in the collection; the active skin is marked as in use. |
| Play audio with a skin that has a spectrum or waveform visualization. | The visualization responds to playback. |
| Select 20 FPS from the drawing-frequency menu. | The drawing cap is applied; compare CPU usage under the same playback conditions. |
| Restart Qmmp. | The active skin is restored if it is still available. |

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
- **High CPU usage** — Try a lower drawing frequency with the right-click
  menu and compare the same skin and track. The drawing limit does not
  itself guarantee a particular CPU usage.
- **Missing skin features** — A skin may depend on unsupported MAKI or
  Wasabi behavior. Report the affected control or visualization and the
  skin name rather than assuming all `.wal` skins are fully compatible.

## Contributing

For in-tree builds, add this directory with add_subdirectory after the
qmmp and qmmpui targets are defined and PLUGIN_DIR is set.
Keep Qt integration changes in engine/wal.cpp and engine/*.h, and Rust
host changes in engine/src.
Report Qmmp, Qt and Rust versions with reproduction steps.

## License and provenance

GPL-3.0-or-later. See [LICENSE](LICENSE). The Rust host and rasterizer adapt the
[Walkit example](https://github.com/mattijsf/walkit/tree/9d67e806067c74942bd4878af400f890e7817c67).
The bundled Walkit 1.3.1 source retains a local change in
walkit/crates/walkit/src/runtime/build.rs for legacy Wasabi frame names.
The workspace is reduced to the core crate. Upstream example assets and
external test fixtures are omitted. The standalone preview takes a skin path.
