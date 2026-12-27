use std::ffi::{c_char, CString};
extern "C" {
    fn preview(n: i32, args: *mut *mut c_char) -> i32;
}
fn main() {
    if std::env::args().any(|a|a=="--screenshot"){std::env::set_var("QT_QPA_PLATFORMTHEME","none");std::env::set_var("QT_STYLE_OVERRIDE","Fusion");}
    std::hint::black_box(qmmp_wal::paint_all as *const ());
    let mut args: Vec<_> = std::env::args()
        .map(|a| CString::new(a).unwrap().into_raw())
        .collect();
    args.push(std::ptr::null_mut());
    std::process::exit(unsafe { preview(args.len() as i32 - 1, args.as_mut_ptr()) })
}
