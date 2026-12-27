use std::{env, process::Command};
fn main() {
    println!("cargo:rerun-if-env-changed=WALKIT_CMAKE");
    if env::var_os("WALKIT_CMAKE").is_some() {return;}
    println!("cargo:rerun-if-changed=manager.h");
    println!("cargo:rerun-if-changed=wal.cpp");
    println!("cargo:rerun-if-changed=meter.h");
    let out = env::var("OUT_DIR").unwrap();
    let status = Command::new("sh")
        .arg("-ec")
        .arg(
            r#"
 export PKG_CONFIG_PATH=/usr/lib/qmmp/pkgconfig:$PKG_CONFIG_PATH
 /usr/lib/qt6/libexec/moc -I/usr/include $(pkg-config --cflags qmmpui) wal.cpp -o "$OUT_DIR/wal.moc"
 g++ -O2 -I. -std=c++17 -fPIC -I"$OUT_DIR" $(pkg-config --cflags qmmpui) -c wal.cpp -o "$OUT_DIR/wal.o"
 ar rcs "$OUT_DIR/libwalqt.a" "$OUT_DIR/wal.o"
 "#,
        )
        .status()
        .unwrap();
    assert!(status.success());
    println!("cargo:rustc-link-search=native={out}");
    println!("cargo:rustc-link-search=native=/usr/lib/qmmp");
    println!("cargo:rustc-link-lib=static=walqt");
    for lib in [
        "qmmpui",
        "qmmp",
        "Qt6Widgets",
        "Qt6Gui",
        "Qt6Network",
        "Qt6Core",
        "stdc++",
    ] {
        println!("cargo:rustc-link-lib={lib}");
    }
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/qmmp");
}
