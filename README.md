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

### 1. Prepare the toolchain

You need CMake 3.18+, a C++17 compiler, pkg-config, Git, Qt 6 Widgets and
Network development files, and a recent stable Rust toolchain (rustc and
Cargo). The locked image 0.25.10 dependency alone requires Rust 1.88 or
newer, so prefer the current stable toolchain. Use [rustup](https://rustup.rs/)
if your distribution's Rust is too old for the locked dependencies. Cargo needs access to crates.io on the
first build unless the dependencies are already cached.

For Debian/Ubuntu-based distributions, the following installs the basic
plugin build tools:

```sh
sudo apt update
sudo apt install build-essential cmake pkg-config git file qt6-base-dev
rustc --version
cargo --version
```

### 2. Check Qmmp and its development files

Walkit requires **Qmmp 2.3 or later built with Qt 6**, including the matching
headers, libraries and `qmmpui.pc`. Installing only the Qmmp player is not
necessarily enough. Check the actual installation before building:

```sh
command -v qmmp
qmmp --version
pkg-config --modversion qmmpui
pkg-config --variable=pcfiledir qmmpui
pkg-config --atleast-version=2.3 qmmpui
```

The last command must succeed (exit status 0). If Qmmp and its development
files are already compatible, skip to step 3. Ensure the player you will run
and the SDK reported by pkg-config come from the same Qmmp installation.

**Known working SDK path:** On a Qmmp 2.3.1 installation under
`/usr/lib/qmmp`, pkg-config may not find its SDK automatically. If
`/usr/lib/qmmp/pkgconfig/qmmpui.pc` exists, run:

```sh
export PKG_CONFIG_PATH="/usr/lib/qmmp/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
pkg-config --modversion qmmpui
pkg-config --atleast-version=2.3 qmmpui
```

This returned `2.3.1` in a confirmed build on MX Linux (x86_64).
For other layouts, locate the actual `qmmpui.pc`; do not assume the
example directory exists.

The standard Debian 12 (Bookworm) package is
[Qmmp 1.6.2](https://packages.debian.org/bookworm/qmmp), and Debian 13
(Trixie) ships [Qmmp 2.2.4](https://packages.debian.org/trixie/qmmp).
Neither meets this plugin's declared minimum. Do not bypass the CMake
version check or mix Qt 5 and Qt 6 Qmmp libraries.

#### If your distribution does not provide Qmmp 2.3+ with development files

Build a compatible Qmmp release from the
[official source downloads](https://qmmp.ylsoftware.com/downloads.php).
The example below uses the archived
[Qmmp 2.3.3 release](https://sourceforge.net/projects/qmmp-dev/files/qmmp/2.3/)
and a private installation prefix, so it does not overwrite a
distribution-managed Qmmp. It is a source-build example, not a prebuilt
package or a claim of testing on every distribution.

In addition to the basic toolchain above, install Qmmp's own development
dependencies. A starting set for Debian 12/13, with common audio input
and output plugins, is:

```sh
sudo apt install curl bzip2 qt6-base-dev-tools qt6-tools-dev \
  qt6-l10n-tools qt6-multimedia-dev libqt6opengl6-dev libx11-dev \
  libarchive-dev libasound2-dev libpulse-dev libmpg123-dev \
  libflac-dev libvorbis-dev libcurl4-openssl-dev
```

Also install the TagLib development package appropriate to your release:
`sudo apt install libtag1-dev` on Debian 12, or
`sudo apt install libtag-dev` on Debian 13.

Other codecs and optional features may require additional packages.
Consult the README in the Qmmp source archive and its CMake configuration
summary. Make sure at least one usable audio output (e.g. ALSA or
PulseAudio) and the input decoder for your test audio file are enabled,
as well as a standard user interface.

Download and extract the source archive in a working directory where
you have write access, then build and install it. No sudo is needed for
this private installation.

```sh
curl -fL -o qmmp-2.3.3.tar.bz2 \
  https://downloads.sourceforge.net/project/qmmp-dev/qmmp/2.3/qmmp-2.3.3.tar.bz2
tar -xjf qmmp-2.3.3.tar.bz2
cd qmmp-2.3.3
export QMMP_PREFIX="$HOME/.local/opt/qmmp-2.3.3"
cmake -S . -B build -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_INSTALL_PREFIX="$QMMP_PREFIX"
cmake --build build --parallel 2
cmake --install build
```

Alternatively, download the same archive manually from the official release
page if the mirror redirects or fails. Stop and resolve any configure,
build or install errors before continuing.

Find the installed pkg-config file and UI plugin directory:

```sh
find "$QMMP_PREFIX" -name qmmpui.pc -print
find "$QMMP_PREFIX" -type d -name Ui -print
```

If no `qmmpui.pc` is found, the necessary development files have not
been installed; check Qmmp's build/install output. With a fresh private
prefix containing only this Qmmp installation, select its SDK and runtime:

```sh
QMMP_PC="$(find "$QMMP_PREFIX" -name qmmpui.pc -print -quit)"
if [ -n "$QMMP_PC" ]; then
  export PKG_CONFIG_PATH="$(dirname "$QMMP_PC")${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
  export PATH="$QMMP_PREFIX/bin:$PATH"
  pkg-config --modversion qmmpui
  pkg-config --variable=pcfiledir qmmpui
  if pkg-config --atleast-version=2.3 qmmpui; then
    export LD_LIBRARY_PATH="$(pkg-config --variable=libdir qmmpui)${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
    command -v qmmp
    "$QMMP_PREFIX/bin/qmmp" --version
  else
    echo "Qmmp SDK is too old; stop and check PKG_CONFIG_PATH." >&2
  fi
else
  echo "qmmpui.pc not found; stop and check the Qmmp installation." >&2
fi
```

Do not continue if these checks fail or select the wrong installation.
Keep using the same terminal for the plugin build and for launching your
private Qmmp, so the environment points to the matching libraries.
Quit any other running Qmmp instance first; a private installation
does not automatically isolate the Qmmp user settings.

### 3. Build and stage the Walkit module

Return to your working directory (outside the Qmmp source tree if you
built it in step 2), then:

```sh
git clone https://github.com/Renetrox/qmmp-walkit.git &&
cd qmmp-walkit &&
pkg-config --atleast-version=2.3 qmmpui &&
cmake -S . -B build -DCMAKE_BUILD_TYPE=Release &&
cmake --build build --target walkit --parallel 2 &&
DESTDIR="$PWD/build/stage" cmake --install build
```

If pkg-config cannot find qmmpui, add the directory containing
`qmmpui.pc` to `PKG_CONFIG_PATH` as shown above. CMake builds the locked
Rust dev profile with per-package optimizations. Staging leaves the
system installation untouched. The chained commands stop at the first error,
so a failed configure will not be followed by a build or install attempt.

**Confirmed build:** Qmmp 2.3.1 SDK, Qt 6, GCC 12.2.0 on x86_64 MX Linux.
The plugin linked successfully and staged to
`build/stage/usr/lib/qmmp/plugins/Ui/libwalkit.so` after setting
`PKG_CONFIG_PATH` as above. This confirms compilation and staging on that
configuration; runtime checks are separate.

## Install on Linux

Run the commands above from the repository root. The last command stages
the plugin under `build/stage` for inspection. Qmmp still needs the module
in its own `Ui` directory. Check both paths before installing.

```sh
find build/stage -name libwalkit.so -print
grep '^WALKIT_UI_DIR:PATH=' build/CMakeCache.txt
```

The staged path should end with the configured directory and `/libwalkit.so`.
Confirm that the directory belongs to the Qmmp installation you will actually
run and contains its other UI plugins. For a private Qmmp installation, use
the exact `Ui` directory found under `$QMMP_PREFIX` in step 2, not a system
directory. The default destination is derived from qmmpui's libdir, but
Qmmp layouts can differ. If it differs, substitute the actual absolute path
below, then rebuild and stage again.

```sh
cmake -S . -B build -DWALKIT_UI_DIR=/absolute/path/to/plugins/Ui
cmake --build build --target walkit --parallel 2
DESTDIR="$PWD/build/stage-corrected" cmake --install build
find build/stage-corrected -name libwalkit.so -print
grep '^WALKIT_UI_DIR:PATH=' build/CMakeCache.txt
```

Before installing, inspect the newly built module and its resolved shared
libraries:

```sh
file build/libwalkit.so
ldd build/libwalkit.so
```

Check that there are no missing libraries and that Qmmp/Qt 6 resolve to the
intended versions. This is a dependency check, not a substitute for
loading the plugin in Qmmp.

Quit Qmmp completely, including its tray process. If the destination already
contains `libwalkit.so`, back it up outside the plugin directory first.
For a user-writable destination (including the private prefix):

```sh
cmake --install build
```

For a system-owned directory, instead run the following from a trusted
standalone build:

```sh
sudo cmake --install build
```

Check that the install log lists the expected absolute path to
`libwalkit.so`. Save that path for removal. Launch the matching Qmmp
binary (from the same terminal if using a private installation) and
follow the Getting started instructions.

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

For a user-writable plugin directory, omit `sudo`.
Restart Qmmp and confirm that the other interface still opens.

## Troubleshooting

- **qmmpui missing or too old** — Run `pkg-config --modversion qmmpui`.
  Install the matching development files or follow the source-build example
  above. Check that `PKG_CONFIG_PATH` points to the correct `qmmpui.pc` and
  `pkg-config --atleast-version=2.3 qmmpui` succeeds.
- **Qt or Rust missing** — Check the Qt 6 Widgets and Network development
  packages and run `rustc --version` and `cargo --version` in the build shell.
  Rerun CMake after correcting the environment.
- **Walkit missing after restart** — Compare the install log with the active
  Qmmp plugin directory. A file only under `build/stage` is still staged.
  Run `ldd build/libwalkit.so` to check for missing or mismatched libraries.
  Start the matching Qmmp from a terminal and check for loader errors.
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
