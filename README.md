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

## Contributing

For in-tree builds, add this directory with add_subdirectory after the
qmmp and qmmpui targets are defined and PLUGIN_DIR is set.
Keep Qt integration changes in engine/wal.cpp and engine/*.h, and Rust
host changes in engine/src. For a smoke test, install libwalkit.so in a
test Qmmp installation, select Walkit under Plugins > Interfaces, restart,
load a local .wal and check playback, pause, seeking and skin switching.
Report Qmmp, Qt and Rust versions with reproduction steps.

## License and provenance

GPL-3.0-or-later. See LICENSE. The Rust host and rasterizer adapt the
[Walkit example](https://github.com/mattijsf/walkit/tree/9d67e806067c74942bd4878af400f890e7817c67).
The bundled Walkit 1.3.1 source retains a local change in
walkit/crates/walkit/src/runtime/build.rs for legacy Wasabi frame names.
The workspace is reduced to the core crate. Upstream example assets and
external test fixtures are omitted. The standalone preview takes a skin path.
